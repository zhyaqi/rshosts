use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::aggregate::normalize_source;
use crate::model::WriteMode;
use crate::{CoreError, CoreResult};

const CONTENT_START_MARKER: &str = "# --- SWITCHHOSTS_CONTENT_START ---";
const CONTENT_END_MARKER: &str = "# --- SWITCHHOSTS_CONTENT_END ---";

#[derive(Debug, Clone)]
pub struct ApplyOutcome {
    pub previous_content: String,
    pub content: String,
    pub changed: bool,
    pub elevated: bool,
    pub history_warning: Option<String>,
}

pub fn system_hosts_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SWH_SYSTEM_HOSTS_PATH") {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "windows")]
    {
        let windows_dir = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        return PathBuf::from(windows_dir)
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts");
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from("/etc/hosts")
    }
}

pub fn build_applied_hosts(
    previous: &str,
    aggregated: &str,
    mode: WriteMode,
) -> CoreResult<String> {
    let previous = normalize_source(previous);
    let aggregated = normalize_source(aggregated);
    if aggregated.contains('\0') {
        return Err(CoreError::InvalidData(
            "hosts content contains a NUL character".into(),
        ));
    }
    Ok(match mode {
        WriteMode::Overwrite => ensure_final_newline(aggregated.trim_end()),
        WriteMode::Append => make_append_content(&previous, &aggregated),
    })
}

pub fn apply_hosts_to_path(
    target: &Path,
    aggregated: &str,
    mode: WriteMode,
    history_dir: Option<&Path>,
    history_limit: usize,
) -> CoreResult<ApplyOutcome> {
    let previous_bytes = match fs::read(target) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(CoreError::io(target, error)),
    };
    let previous = decode_system_hosts(&previous_bytes)?;
    let content = build_applied_hosts(&previous, aggregated, mode)?;
    let disk_content = native_line_endings(&content);

    if previous_bytes == disk_content.as_bytes() {
        return Ok(ApplyOutcome {
            previous_content: previous,
            content,
            changed: false,
            elevated: false,
            history_warning: None,
        });
    }

    fs::write(target, disk_content.as_bytes()).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            CoreError::PermissionDenied
        } else {
            CoreError::io(target, error)
        }
    })?;

    let history_warning = history_dir.and_then(|directory| {
        record_snapshot(directory, &previous_bytes, history_limit)
            .err()
            .map(|error| error.to_string())
    });

    Ok(ApplyOutcome {
        previous_content: previous,
        content,
        changed: true,
        elevated: false,
        history_warning,
    })
}

pub fn apply_system_hosts(
    aggregated: &str,
    mode: WriteMode,
    history_dir: Option<&Path>,
    history_limit: usize,
) -> CoreResult<ApplyOutcome> {
    let target = system_hosts_path();
    match apply_hosts_to_path(&target, aggregated, mode, history_dir, history_limit) {
        Ok(outcome) => Ok(outcome),
        Err(CoreError::PermissionDenied) => {
            let previous_bytes = match fs::read(&target) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(CoreError::io(&target, error)),
            };
            let previous = decode_system_hosts(&previous_bytes)?;
            let content = build_applied_hosts(&previous, aggregated, mode)?;
            let disk_content = native_line_endings(&content);
            let payload_dir = history_dir
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir);
            fs::create_dir_all(&payload_dir).map_err(|error| CoreError::io(&payload_dir, error))?;
            let payload = payload_dir.join("elevated-apply.hosts");
            fs::write(&payload, disk_content.as_bytes())
                .map_err(|error| CoreError::io(&payload, error))?;
            run_elevated_writer(&payload)?;

            let actual = fs::read(&target).map_err(|error| CoreError::io(&target, error))?;
            if actual != disk_content.as_bytes() {
                return Err(CoreError::ElevationFailed(
                    "提权进程已结束，但系统 hosts 内容没有更新".into(),
                ));
            }
            let _ = fs::remove_file(&payload);
            let history_warning = history_dir.and_then(|directory| {
                record_snapshot(directory, &previous_bytes, history_limit)
                    .err()
                    .map(|error| error.to_string())
            });
            Ok(ApplyOutcome {
                previous_content: previous,
                content,
                changed: true,
                elevated: true,
                history_warning,
            })
        }
        Err(error) => Err(error),
    }
}

pub fn elevated_write_from_payload(payload: &Path) -> CoreResult<()> {
    let bytes = fs::read(payload).map_err(|error| CoreError::io(payload, error))?;
    let target = system_hosts_path();
    fs::write(&target, bytes).map_err(|error| CoreError::io(&target, error))
}

fn decode_system_hosts(bytes: &[u8]) -> CoreResult<String> {
    if bytes.starts_with(&[0xff, 0xfe]) {
        if (bytes.len() - 2) % 2 != 0 {
            return Err(CoreError::InvalidData(
                "incomplete UTF-16LE hosts file".into(),
            ));
        }
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        return String::from_utf16(&units)
            .map_err(|error| CoreError::InvalidData(error.to_string()));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        if (bytes.len() - 2) % 2 != 0 {
            return Err(CoreError::InvalidData(
                "incomplete UTF-16BE hosts file".into(),
            ));
        }
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        return String::from_utf16(&units)
            .map_err(|error| CoreError::InvalidData(error.to_string()));
    }
    if bytes.contains(&0) {
        return Err(CoreError::InvalidData(
            "hosts file contains NUL bytes".into(),
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|error| {
        CoreError::InvalidData(format!("hosts file is not valid UTF-8: {error}"))
    })?;
    Ok(text.to_string())
}

fn make_append_content(previous_lf: &str, new_content_lf: &str) -> String {
    let (head, tail) = split_around_managed_section(previous_lf);
    let head = head.trim_end();
    let tail = tail.trim();
    let content = strip_marker_lines(new_content_lf);
    let content = content.trim();

    let mut parts = Vec::new();
    if !head.is_empty() {
        parts.push(head.to_string());
    }
    if !content.is_empty() {
        parts.push(format!(
            "{CONTENT_START_MARKER}\n\n{content}\n\n{CONTENT_END_MARKER}"
        ));
    } else if !tail.is_empty() {
        parts.push(format!("{CONTENT_START_MARKER}\n\n{CONTENT_END_MARKER}"));
    }
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    ensure_final_newline(&parts.join("\n\n"))
}

fn split_around_managed_section(previous: &str) -> (&str, &str) {
    let Some((start, start_end)) = find_marker_line(previous, 0, CONTENT_START_MARKER) else {
        return (previous, "");
    };
    let head = &previous[..start];
    match find_marker_line(previous, start_end, CONTENT_END_MARKER) {
        Some((_, end_end)) => (head, &previous[end_end..]),
        None => (head, ""),
    }
}

fn find_marker_line(text: &str, from: usize, marker: &str) -> Option<(usize, usize)> {
    let mut line_start = from;
    for segment in text[from..].split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        if line.trim() == marker {
            return Some((line_start, line_start + line.len()));
        }
        line_start += segment.len();
    }
    None
}

fn strip_marker_lines(content: &str) -> String {
    content
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            trimmed != CONTENT_START_MARKER && trimmed != CONTENT_END_MARKER
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn ensure_final_newline(content: &str) -> String {
    if content.is_empty() {
        String::new()
    } else {
        format!("{}\n", content.trim_end_matches('\n'))
    }
}

fn record_snapshot(directory: &Path, bytes: &[u8], limit: usize) -> CoreResult<()> {
    fs::create_dir_all(directory).map_err(|error| CoreError::io(directory, error))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let path = directory.join(format!("system-hosts-{stamp}.hosts"));
    crate::storage::atomic_write(&path, bytes)?;
    let mut files = fs::read_dir(directory)
        .map_err(|error| CoreError::io(directory, error))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .collect::<Vec<_>>();
    files.sort_by_key(|entry| {
        entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::UNIX_EPOCH)
    });
    let remove_count = files.len().saturating_sub(limit.max(1));
    for entry in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(entry.path());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn native_line_endings(content: &str) -> String {
    content.replace('\n', "\r\n")
}

#[cfg(not(target_os = "windows"))]
fn native_line_endings(content: &str) -> String {
    content.to_string()
}

#[cfg(target_os = "windows")]
fn run_elevated_writer(payload: &Path) -> CoreResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(Some(0)).collect()
    }

    let executable =
        std::env::current_exe().map_err(|error| CoreError::ElevationFailed(error.to_string()))?;
    let executable = wide(executable.as_os_str());
    let payload_arg = format!("--elevated-write \"{}\"", payload.display());
    let parameters: Vec<u16> = std::ffi::OsStr::new(&payload_arg)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let verb: Vec<u16> = std::ffi::OsStr::new("runas")
        .encode_wide()
        .chain(Some(0))
        .collect();

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = executable.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.nShow = SW_HIDE as i32;

    let launched = unsafe { ShellExecuteExW(&mut info) };
    if launched == 0 {
        return Err(CoreError::ElevationFailed(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    if info.hProcess.is_null() {
        return Err(CoreError::ElevationFailed(
            "Windows did not return the elevated process handle".into(),
        ));
    }
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut exit_code = 1u32;
        let read_ok = GetExitCodeProcess(info.hProcess, &mut exit_code);
        CloseHandle(info.hProcess);
        if read_ok == 0 || exit_code != 0 {
            return Err(CoreError::ElevationFailed(format!(
                "elevated writer exited with code {exit_code}"
            )));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_elevated_writer(payload: &Path) -> CoreResult<()> {
    let executable =
        std::env::current_exe().map_err(|error| CoreError::ElevationFailed(error.to_string()))?;
    let command = format!(
        "{} --elevated-write {}",
        shell_quote(&executable.to_string_lossy()),
        shell_quote(&payload.to_string_lossy())
    );
    let script = format!(
        "do shell script {} with administrator privileges",
        applescript_quote(&command)
    );
    let status = std::process::Command::new("osascript")
        .args(["-e", &script])
        .status()
        .map_err(|error| CoreError::ElevationFailed(error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CoreError::ElevationFailed(
            "administrator authorization was cancelled".into(),
        ))
    }
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn run_elevated_writer(payload: &Path) -> CoreResult<()> {
    let executable =
        std::env::current_exe().map_err(|error| CoreError::ElevationFailed(error.to_string()))?;
    let status = std::process::Command::new("pkexec")
        .arg(executable)
        .arg("--elevated-write")
        .arg(payload)
        .status()
        .map_err(|error| CoreError::ElevationFailed(error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CoreError::ElevationFailed(
            "administrator authorization was cancelled".into(),
        ))
    }
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn applescript_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPEND_CASES: &str = include_str!("../tests/fixtures/hosts_append_cases.json");

    #[test]
    fn append_mode_preserves_foreign_head_and_tail() {
        let previous = "127.0.0.1 localhost\n# --- SWITCHHOSTS_CONTENT_START ---\nold\n# --- SWITCHHOSTS_CONTENT_END ---\n# foreign tail\n";
        let result = build_applied_hosts(previous, "10.0.0.1 new.test", WriteMode::Append).unwrap();
        assert!(result.contains("127.0.0.1 localhost"));
        assert!(result.contains("10.0.0.1 new.test"));
        assert!(!result.contains("\nold\n"));
        assert!(result.contains("# foreign tail"));
    }

    #[test]
    fn overwrite_mode_discards_previous_content() {
        let result =
            build_applied_hosts("foreign\n", "10.0.0.1 new.test\n", WriteMode::Overwrite).unwrap();
        assert_eq!(result, "10.0.0.1 new.test\n");
    }

    #[test]
    fn append_mode_matches_the_upstream_behavior_contract() {
        let document: serde_json::Value = serde_json::from_str(APPEND_CASES).unwrap();
        for case in document["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut content = case["previous"].as_str().unwrap().to_string();
            for payload in case["applies"].as_array().unwrap() {
                content =
                    build_applied_hosts(&content, payload.as_str().unwrap(), WriteMode::Append)
                        .unwrap();
            }
            assert_eq!(
                content,
                case["expected"].as_str().unwrap(),
                "append fixture `{name}`"
            );
        }
    }

    #[test]
    fn writes_to_a_path_and_skips_byte_identical_apply() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("hosts");
        std::fs::write(&target, "127.0.0.1 localhost\n").unwrap();
        let history = temp.path().join("history");
        let first = apply_hosts_to_path(
            &target,
            "10.0.0.1 test\n",
            WriteMode::Append,
            Some(&history),
            10,
        )
        .unwrap();
        assert!(first.changed);
        let second = apply_hosts_to_path(
            &target,
            "10.0.0.1 test\n",
            WriteMode::Append,
            Some(&history),
            10,
        )
        .unwrap();
        assert!(!second.changed);
    }
}
