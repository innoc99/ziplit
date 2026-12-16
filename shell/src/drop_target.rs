use super::*;
use std::cell::{Cell, RefCell};
use windows::Win32::{
    Foundation::POINTL,
    System::{
        Com::{IDataObject, IPersist_Impl, IPersistFile, IPersistFile_Impl, STGM},
        Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl},
        SystemServices::MODIFIERKEYS_FLAGS,
    },
    UI::Shell::SHCreateShellItemArrayFromDataObject,
};

pub(super) const ID: GUID = GUID::from_u128(0xace684e3_6b78_41a7_bf0e_c3c8c1f0315e);

#[implement(IPersistFile, IDropTarget)]
#[derive(Default)]
pub(super) struct ZipDrop {
    target: RefCell<Option<PathBuf>>,
    allowed: Cell<bool>,
}

impl IPersist_Impl for ZipDrop_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Ok(ID)
    }
}

impl IPersistFile_Impl for ZipDrop_Impl {
    fn IsDirty(&self) -> HRESULT {
        S_FALSE
    }
    fn Load(&self, name: &PCWSTR, _: STGM) -> Result<()> {
        self.target.take();
        self.allowed.set(false);
        if name.is_null() {
            return Err(E_POINTER.into());
        }
        let path = PathBuf::from(OsString::from_wide(unsafe { name.as_wide() }));
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            return Err(E_INVALIDARG.into());
        }
        self.target.replace(Some(path));
        Ok(())
    }
    fn Save(&self, _: &PCWSTR, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SaveCompleted(&self, _: &PCWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCurFile(&self) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
}

fn sources(data: Ref<IDataObject>, target: &std::path::Path) -> Result<Vec<PathBuf>> {
    let items: IShellItemArray =
        unsafe { SHCreateShellItemArrayFromDataObject(data.as_ref().ok_or(E_POINTER)?)? };
    let files = selection((&items).into())?;
    if files.is_empty()
        || files
            .iter()
            .any(|p| !p.is_absolute() || target.starts_with(p))
    {
        return Err(E_INVALIDARG.into());
    }
    Ok(files)
}

// 원본은 항상 보존한다. 이동 전용 드래그는 수락하지 않는다.
fn effect(out: *mut DROPEFFECT, accept: bool) -> Result<()> {
    let out = unsafe { out.as_mut() }.ok_or(E_POINTER)?;
    *out = if accept && out.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    };
    Ok(())
}

impl IDropTarget_Impl for ZipDrop_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        let target = self.target.borrow().clone();
        self.allowed
            .set(target.is_some_and(|p| sources(data, &p).is_ok()));
        effect(out, self.allowed.get())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        effect(out, self.allowed.get())
    }
    fn DragLeave(&self) -> Result<()> {
        self.allowed.set(false);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        effect(out, self.allowed.replace(false))?;
        if unsafe { *out } == DROPEFFECT_NONE {
            return Ok(());
        }
        unsafe {
            *out = DROPEFFECT_NONE;
        }
        let target = self.target.borrow().clone().ok_or(E_INVALIDARG)?;
        let files = sources(data, &target)?;
        Command::new(executable()?)
            .args(["--add-to-zip", "--"])
            .arg(target)
            .args(files)
            .spawn()
            .map_err(|e| {
                Error::new(
                    HRESULT::from_win32(e.raw_os_error().unwrap_or(31) as u32),
                    e.to_string(),
                )
            })?;
        unsafe {
            *out = DROPEFFECT_COPY;
        }
        Ok(())
    }
}

#[test]
fn zip_only_and_copy_only() -> Result<()> {
    use windows::{
        Win32::System::{Com::STGM_READ, Ole::DROPEFFECT_MOVE},
        core::w,
    };
    let mut raw = ptr::null_mut();
    unsafe { DllGetClassObject(&ID, &IClassFactory::IID, &mut raw).ok()? };
    let factory = unsafe { IClassFactory::from_raw(raw) };
    let file: IPersistFile = unsafe { factory.CreateInstance(None::<&IUnknown>)? };
    let _: IDropTarget = file.cast()?;
    unsafe {
        assert!(file.Load(w!(r"C:\test.7z"), STGM_READ).is_err());
        file.Load(w!(r"C:\한 글.ZIP"), STGM_READ)?;
    }
    let mut mode = DROPEFFECT_MOVE;
    effect(&mut mode, true)?;
    assert_eq!(mode, DROPEFFECT_NONE);
    mode = DROPEFFECT_MOVE | DROPEFFECT_COPY;
    effect(&mut mode, true)?;
    assert_eq!(mode, DROPEFFECT_COPY);
    Ok(())
}

#[test]
fn explorer_data_accepts_a_file_and_rejects_itself() -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::{
        System::Ole::{OleInitialize, OleUninitialize},
        UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
    };
    let path = std::env::current_exe().unwrap();
    let full: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        OleInitialize(None)?;
        {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(full.as_ptr()), None)?;
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
            let zip = path.with_extension("zip");
            assert_eq!(sources((&data).into(), &zip)?, [path.clone()]);
            assert!(sources((&data).into(), &path).is_err());
            let file: IPersistFile = ZipDrop::default().into();
            let target: IDropTarget = file.cast()?;
            let name: Vec<_> = zip.as_os_str().encode_wide().chain([0]).collect();
            file.Load(PCWSTR(name.as_ptr()), STGM::default())?;
            let mut mode = DROPEFFECT_COPY;
            target.DragEnter(
                &data,
                MODIFIERKEYS_FLAGS::default(),
                POINTL::default(),
                &mut mode,
            )?;
            assert_eq!(mode, DROPEFFECT_COPY);
            target.DragLeave()?;
            target.DragOver(MODIFIERKEYS_FLAGS::default(), POINTL::default(), &mut mode)?;
            assert_eq!(mode, DROPEFFECT_NONE);
        }
        OleUninitialize();
    }
    Ok(())
}
