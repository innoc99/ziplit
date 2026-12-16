use ziplit::archive::Modified;

pub(crate) fn date_label(modified: Modified) -> Option<String> {
    Some(match modified {
        Modified::Local {
            year,
            month,
            day,
            hour,
            minute,
        } => format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
        Modified::System(time) => chrono::DateTime::<chrono::Local>::from(time)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    })
}

pub(crate) mod theme {
    use serde::{Deserialize, Serialize};
    use std::{fs, io, path::PathBuf};

    #[derive(Deserialize, Serialize, Default)]
    #[serde(rename_all = "lowercase")]
    pub(crate) enum Preference {
        Light,
        #[default]
        System,
        Dark,
    }

    fn path() -> io::Result<PathBuf> {
        Ok(std::env::home_dir()
            .ok_or_else(|| io::Error::other("설정 경로를 찾을 수 없어요."))?
            .join("Library/Application Support/net.agentlit.ziplit/theme.json"))
    }

    impl Preference {
        pub(crate) fn load() -> Self {
            path()
                .and_then(fs::read)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default()
        }

        pub(crate) fn save(self) -> io::Result<()> {
            let path = path()?;
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, serde_json::to_vec(&self)?)
        }
    }
}
