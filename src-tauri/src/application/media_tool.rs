//! Resolve installed media executables without changing the process environment.
use std::path::PathBuf;

pub(crate) fn resolve_media_tool(tool: &str) -> PathBuf {
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(executable) = find_windows_tool(tool, &path) {
            return executable;
        }
    }
    PathBuf::from(tool)
}

#[cfg(windows)]
fn find_windows_tool(tool: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let executable = format!("{tool}.exe");
    let standard = std::env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&executable))
        .find(|candidate| candidate.is_file());
    if standard.is_some() {
        return standard;
    }
    // Rust keeps semicolons inside quotes. One stray quote in an inherited
    // Windows PATH can therefore hide every later directory. Recover only this
    // malformed case; valid quoted directories (including semicolons) stay intact.
    let path = path.to_str()?;
    if path.chars().filter(|character| *character == '"').count() % 2 == 0 {
        return None;
    }
    path.split(';')
        .map(|entry| PathBuf::from(entry.trim().trim_matches('"')))
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&executable))
        .find(|candidate| candidate.is_file())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs, time::SystemTime};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "ai-studio-media-tool-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn tool(&self, directory: &str) -> PathBuf {
            let directory = self.0.join(directory);
            fs::create_dir(&directory).unwrap();
            let executable = directory.join("ffprobe.exe");
            fs::write(&executable, b"owned path-resolution fixture").unwrap();
            executable
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn unmatched_path_quote_does_not_hide_installed_media_tools() {
        let fixture = Fixture::new();
        let executable = fixture.tool("ffmpeg bin");
        let broken = OsString::from(format!(
            "\"{};{}",
            fixture.0.join("other app").display(),
            executable.parent().unwrap().display()
        ));
        assert_eq!(find_windows_tool("ffprobe", &broken), Some(executable));
    }

    #[test]
    fn valid_quoted_paths_preserve_semicolons_and_search_order() {
        let fixture = Fixture::new();
        let first = fixture.tool("first; tools");
        let second = fixture.tool("second");
        let path =
            std::env::join_paths([first.parent().unwrap(), second.parent().unwrap()]).unwrap();
        assert_eq!(find_windows_tool("ffprobe", &path), Some(first));
    }

    #[test]
    fn empty_relative_and_missing_entries_are_not_resolved_as_installed_tools() {
        let fixture = Fixture::new();
        let path = OsString::from(format!(";relative;{}", fixture.0.join("missing").display()));
        assert_eq!(find_windows_tool("ffprobe", &path), None);
    }

    #[test]
    fn recovered_tool_can_start_with_the_malformed_child_path_unchanged() {
        use std::os::windows::process::CommandExt;
        let fixture = Fixture::new();
        let executable = fixture.tool("ffmpeg bin");
        let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        fs::copy(shell, &executable).unwrap();
        let broken = OsString::from(format!(
            "\"missing;{}",
            executable.parent().unwrap().display()
        ));
        let output = std::process::Command::new(find_windows_tool("ffprobe", &broken).unwrap())
            .args(["/d", "/c", "exit", "0"])
            .env("PATH", &broken)
            .creation_flags(0x0800_0000)
            .output()
            .unwrap();
        assert!(output.status.success());
    }
}
