use super::{AtomicBool, BUFFER, File, Input, balance, check_cancel, copy};
use anyhow::{Result, ensure};
use rawzip::{CompressionMethod, DataDescriptorOutput, ZipArchiveWriter};
use rayon::prelude::*;
use std::io::{BufWriter, Read, Write};
use std::time::Instant;

const BLOCK: usize = 4 * 1024 * 1024;
const LARGE: u64 = 16 * 1024 * 1024;

pub(super) fn applies(inputs: &[Input]) -> bool {
    // ZIP64 경계에 걸친 파일은 명시적으로 ZIP64 로컬 헤더를 예약하는 기존 작성기를 쓴다.
    inputs.iter().any(|i| !i.directory && i.bytes >= LARGE)
        && inputs
            .iter()
            .all(|i| i.bytes < u64::from(u32::MAX) - 16 * 1024 * 1024)
}

pub(super) fn write(
    file: File,
    inputs: &[Input],
    cancel: &AtomicBool,
    policy: balance::Performance,
    mut progress: impl FnMut(usize, u64),
) -> Result<(usize, u64)> {
    let mut zip = ZipArchiveWriter::new(BufWriter::with_capacity(BUFFER, file));
    let mut count = 0;
    let mut bytes = 0;
    let mut buffer = vec![0; BUFFER];
    let mut budget = balance::Budget::new(policy.zip_limit(BLOCK), policy);
    for input in inputs {
        check_cancel(cancel)?;
        if input.directory {
            let name = format!("{}/", input.name);
            zip.new_dir(name.as_str()).create()?;
            continue;
        }
        let (mut entry, config) = zip
            .new_file(input.name.as_str())
            .compression_method(CompressionMethod::DEFLATE)
            .start()?;
        let mut source = File::open(&input.path)?;
        let descriptor = if input.bytes >= LARGE {
            blocks(
                &mut source,
                &mut entry,
                input.bytes,
                cancel,
                &mut budget,
                |n| progress(count, bytes + n),
            )?
        } else {
            let encoder =
                flate2::write::DeflateEncoder::new(&mut entry, flate2::Compression::fast());
            let mut writer = config.wrap(encoder);
            copy(&mut source, &mut writer, &mut buffer, cancel, |n| {
                progress(count, bytes + n)
            })?;
            let (encoder, descriptor) = writer.finish()?;
            encoder.finish()?;
            descriptor
        };
        bytes += descriptor.uncompressed_size();
        entry.finish(descriptor)?;
        count += 1;
        progress(count, bytes);
    }
    zip.finish()?.flush()?;
    Ok((count, bytes))
}

fn blocks(
    source: &mut File,
    writer: &mut impl Write,
    size: u64,
    cancel: &AtomicBool,
    budget: &mut balance::Budget,
    mut progress: impl FnMut(u64),
) -> Result<DataDescriptorOutput> {
    let mut crc = crc32fast::Hasher::new();
    let mut done = 0;
    while done < size {
        let mut batch = Vec::with_capacity(budget.width);
        let mut loaded = done;
        let mut io = std::time::Duration::ZERO;
        for _ in 0..budget.width {
            if loaded == size {
                break;
            }
            check_cancel(cancel)?;
            let mut chunk = vec![0; (size - loaded).min(BLOCK as u64) as usize];
            let start = Instant::now();
            source.read_exact(&mut chunk)?;
            io = io.max(start.elapsed());
            loaded += chunk.len() as u64;
            crc.update(&chunk);
            batch.push((chunk, loaded == size));
        }
        let packed = if batch.len() > 1
            && let Some(pool) = balance::workers()
        {
            pool.install(|| {
                batch
                    .par_iter()
                    .map(|(data, last)| encode(data, *last))
                    .collect::<Result<Vec<_>>>()
            })?
        } else {
            batch
                .iter()
                .map(|(data, last)| encode(data, *last))
                .collect::<Result<Vec<_>>>()?
        };
        for chunk in packed {
            check_cancel(cancel)?;
            let start = Instant::now();
            writer.write_all(&chunk)?;
            io = io.max(start.elapsed());
        }
        budget.observe(io);
        done = loaded;
        progress(done);
    }
    ensure!(
        source.read(&mut [0])? == 0,
        "압축 중 원본 파일의 크기가 바뀌었어요."
    );
    Ok(DataDescriptorOutput::new(crc.finalize(), done))
}

#[cfg(not(windows))]
fn encode(data: &[u8], last: bool) -> Result<Vec<u8>> {
    // 분할 블록은 바이트 경계에서 끝내고 마지막 블록만 스트림을 종료한다.
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data)?;
    if last {
        Ok(encoder.finish()?)
    } else {
        encoder.flush()?;
        Ok(std::mem::take(encoder.get_mut()))
    }
}

#[cfg(windows)]
fn encode(data: &[u8], last: bool) -> Result<Vec<u8>> {
    use isal_sys::igzip_lib as isa;
    let mut state = Box::<isa::isal_zstream>::new_uninit();
    let mut work = vec![0u8; isa::ISAL_DEF_LVL1_DEFAULT as usize];
    let mut output = vec![0u8; data.len() + data.len() / 65535 * 5 + 128];
    // ISA-L이 초기화한 상태를 제자리에서 사용한다. 입력과 두 출력 버퍼는 호출이 끝날 때까지 이동하지 않는다.
    let written = unsafe {
        let s = state.as_mut_ptr();
        isa::isal_deflate_stateless_init(s);
        (*s).level = 1;
        (*s).level_buf = work.as_mut_ptr();
        (*s).level_buf_size = work.len() as u32;
        (*s).next_in = data.as_ptr().cast_mut();
        (*s).avail_in = data.len() as u32;
        (*s).next_out = output.as_mut_ptr();
        (*s).avail_out = output.len() as u32;
        (*s).end_of_stream = u16::from(last);
        (*s).flush = isa::FULL_FLUSH as _;
        let status = isa::isal_deflate_stateless(s);
        ensure!(
            status == 0 && (*s).avail_in == 0,
            "DEFLATE 블록을 압축하지 못했어요 ({status})."
        );
        (*s).total_out as usize
    };
    output.truncate(written);
    Ok(output)
}
