use std::{fs, io, path::PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub theme: Theme,
    pub highlight_code: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            highlight_code: true,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut settings = Self::default();
        if let Ok(contents) = path().and_then(fs::read_to_string) {
            for line in contents.lines() {
                match line.trim() {
                    "theme=light" => settings.theme = Theme::Light,
                    "theme=dark" => settings.theme = Theme::Dark,
                    "theme=system" => settings.theme = Theme::System,
                    "highlight_code=false" => settings.highlight_code = false,
                    "highlight_code=true" => settings.highlight_code = true,
                    _ => {}
                }
            }
        }
        settings
    }

    pub fn save(self) -> io::Result<()> {
        let path = path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        let content = format!("theme={theme}\nhighlight_code={}\n", self.highlight_code);
        crate::document::write_safely(&path, content.as_bytes())
    }
}

fn path() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| {
            PathBuf::from(dir)
                .join("UmayHub")
                .join("Notepad")
                .join("settings.ini")
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Kullanıcı ayar klasörü bulunamadı.",
            )
        })
}
