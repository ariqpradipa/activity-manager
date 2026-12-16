//! Resolve local desktop applications without launching an external icon helper.
use gpui::{Image, ImageFormat};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

struct DesktopIcons {
    roots: Vec<PathBuf>,
    names: HashMap<String, String>,
}

impl DesktopIcons {
    fn discover() -> Self {
        let mut roots = Vec::new();
        if let Some(home) = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        {
            roots.push(home);
        }
        let dirs =
            env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        roots.extend(env::split_paths(&dirs).filter(|dir| dir.is_absolute()));

        let mut names = HashMap::new();
        for root in &roots {
            let Ok(entries) = fs::read_dir(root.join("applications")) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_none_or(|ext| ext != "desktop") || !path.is_file() {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&path) else {
                    continue;
                };
                let Some((exe, icon)) = desktop_entry(&text) else {
                    continue;
                };
                names
                    .entry(exe.to_lowercase())
                    .or_insert_with(|| icon.to_owned());
            }
        }
        Self { roots, names }
    }

    fn lookup(&self, exe: &str) -> Option<PathBuf> {
        let key = Path::new(exe).file_name()?.to_str()?.to_lowercase();
        let name = self.names.get(&key).unwrap_or(&key);
        if Path::new(name).is_absolute() {
            return Some(name.into());
        }
        if name.contains('/') {
            return None;
        }
        for root in &self.roots {
            for size in [
                "48x48", "64x64", "32x32", "128x128", "256x256", "512x512", "scalable",
            ] {
                let extension = if size == "scalable" { "svg" } else { "png" };
                let path = root.join(format!("icons/hicolor/{size}/apps/{name}.{extension}"));
                if path.is_file() {
                    return Some(path);
                }
            }
            for ext in ["png", "svg"] {
                let path = root.join(format!("pixmaps/{name}.{ext}"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        None
    }
}

fn desktop_entry(text: &str) -> Option<(&str, &str)> {
    let mut exec = None;
    let mut icon = None;
    for line in text
        .lines()
        .skip_while(|l| l.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
    {
        if let Some(cmd) = line.strip_prefix("Exec=") {
            let token = if let Some(rest) = cmd.strip_prefix('"') {
                rest.split_once('"')?.0
            } else {
                cmd.split_whitespace().next()?
            };
            exec = Path::new(token).file_name()?.to_str();
        } else if let Some(value) = line.strip_prefix("Icon=") {
            icon = Some(value.trim());
        }
    }
    let exe = exec?;
    if matches!(
        exe,
        "env" | "flatpak" | "sh" | "bash" | "snap" | "python3" | "java"
    ) {
        return None;
    }
    Some((exe, icon?))
}

pub(super) fn load(exe: &str) -> Option<Image> {
    static INDEX: LazyLock<DesktopIcons> = LazyLock::new(DesktopIcons::discover);
    let path = INDEX.lookup(exe)?;
    let format = match path.extension()?.to_str()? {
        "png" => ImageFormat::Png,
        "svg" => ImageFormat::Svg,
        _ => return None,
    };
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 {
        return None;
    }
    Some(Image::from_bytes(format, fs::read(path).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respects_entry_boundaries_and_quoted_paths() {
        let entry = "[Desktop Entry]\nExec=\"/opt/Example App/example\" %U\nIcon=org.example.App\n[Desktop Action New]\nIcon=other";
        assert_eq!(desktop_entry(entry), Some(("example", "org.example.App")));
        assert!(desktop_entry("[Desktop Entry]\nExec=env VAR=1 firefox\nIcon=firefox").is_none());
    }
}
