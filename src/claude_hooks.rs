//! Load Claude Code hooks only in shells started by Portus.
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const HOOKS: [(&str, &str); 2] = [
    (
        "Notification",
        r#"ctl notify --title "Claude Code" --body "Needs your attention""#,
    ),
    (
        "Stop",
        r#"ctl status --state idle --message "Task finished""#,
    ),
];

pub fn plugin_dirs() -> io::Result<Option<OsString>> {
    static CACHED: OnceLock<Option<OsString>> = OnceLock::new();
    if let Some(cached) = CACHED.get() {
        return Ok(cached.clone());
    }
    let resolved = compute_plugin_dirs()?;
    let _ = CACHED.set(resolved.clone());
    Ok(resolved)
}

fn compute_plugin_dirs() -> io::Result<Option<OsString>> {
    let cache = dirs::cache_dir()
        .ok_or_else(|| io::Error::other("Could not locate the application cache directory"))?
        .join("Portus/claude-plugins");
    let settings_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".claude")));
    let settings = settings_dir
        .and_then(|dir| fs::read(dir.join("settings.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    prepare_plugin(
        &cache,
        &std::env::current_exe()?,
        &settings,
        std::env::var_os("CLAUDE_CODE_PLUGIN_DIRS").as_deref(),
    )
}

fn prepare_plugin(
    cache: &Path,
    executable: &Path,
    settings: &Value,
    inherited: Option<&OsStr>,
) -> io::Result<Option<OsString>> {
    let executable = executable
        .to_str()
        .ok_or_else(|| io::Error::other("Portus executable path is not UTF-8"))?;
    let mut hooks = Map::new();
    for (event, args) in HOOKS {
        // Older Portus versions offered these exact commands for users to paste.
        // Keep an installed hook in charge of its event, including partial setups.
        if has_legacy_hook(&settings["hooks"][event], executable, args) {
            continue;
        }
        let cmd = format!(
            r#"if [ -n "${{PORTUS_SESSION_ID:-}}" ] && [ -S "${{PORTUS_SOCKET:-}}" ]; then {} {args} >/dev/null; fi"#,
            shell_words::quote(executable),
        );
        hooks.insert(
            event.into(),
            json!([{"hooks": [{"type": "command", "command": cmd, "timeout": 5}]}]),
        );
    }

    let mut dirs: Vec<_> = inherited
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|path| !path.as_os_str().is_empty() && path.parent() != Some(cache))
        .collect();
    if !hooks.is_empty() {
        let manifest = json!({
            "name": "portus-terminal",
            "description": "Portus terminal notifications and task status",
            "hooks": hooks
        });
        // Multiple Portus builds or different user hook sets may be open at once.
        let plugin = cache.join(hex::encode(Sha256::digest(manifest.to_string())));
        let path = plugin.join(".claude-plugin/plugin.json");
        if fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .as_ref()
            != Some(&manifest)
        {
            crate::settings::write_config_json(&path, &manifest)?;
        }
        dirs.push(plugin);
    }
    if dirs.is_empty() && inherited.is_none() {
        return Ok(None);
    }
    std::env::join_paths(dirs)
        .map(Some)
        .map_err(io::Error::other)
}

fn has_legacy_hook(groups: &Value, executable: &str, args: &str) -> bool {
    let suffix = format!(" {args}");
    groups
        .as_array()
        .into_iter()
        .flatten()
        .filter(|group| matches!(group["matcher"].as_str(), None | Some("" | "*")))
        .filter_map(|group| group["hooks"].as_array())
        .flatten()
        .filter(|hook| {
            hook["type"] == "command" && hook.as_object().is_some_and(|obj| obj.len() == 2)
        })
        .filter_map(|hook| hook["command"].as_str()?.strip_suffix(&suffix))
        .filter_map(|prefix| shell_words::split(prefix).ok())
        .any(|words| {
            let [exe] = words.as_slice() else {
                return false;
            };
            let path = Path::new(exe);
            exe == executable
                || (path.is_absolute()
                    && path
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("portus"))
                    && path
                        .metadata()
                        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::process::Command;

    fn manifest(plugin: &Path) -> Value {
        serde_json::from_slice(&fs::read(plugin.join(".claude-plugin/plugin.json")).unwrap())
            .unwrap()
    }

    #[test]
    fn local_hooks_preserve_plugin_dirs_and_report_to_the_originating_session() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("plugin cache");
        let exe = tmp.path().join("Portus 'dev'");
        fs::write(
            &exe,
            "#!/bin/sh\nprintf '%s\\n' \"$PORTUS_SESSION_ID\" \"$@\" >> \"$CAPTURE\"\n",
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let other = tmp.path().join("user plugin");
        let dirs = prepare_plugin(&cache, &exe, &Value::Null, Some(other.as_os_str()))
            .unwrap()
            .unwrap();
        let paths: Vec<_> = std::env::split_paths(&dirs).collect();
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], other);
        assert_eq!(
            prepare_plugin(&cache, &exe, &Value::Null, Some(&dirs)).unwrap(),
            Some(dirs)
        );

        let plugin = manifest(&paths[1]);
        let socket = tmp.path().join("bus.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        let capture = tmp.path().join("events");
        for (event, _) in HOOKS {
            let cmd = plugin["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap();
            let mut shell = Command::new("/bin/sh");
            shell
                .args(["-c", cmd])
                .env("CAPTURE", &capture)
                .env("PORTUS_SOCKET", &socket)
                .env_remove("PORTUS_SESSION_ID");
            assert!(shell.status().unwrap().success());
            assert!(
                shell
                    .env("PORTUS_SESSION_ID", "pane-2")
                    .status()
                    .unwrap()
                    .success()
            );
        }
        assert_eq!(
            fs::read_to_string(capture).unwrap(),
            "pane-2\nctl\nnotify\n--title\nClaude Code\n--body\nNeeds your attention\npane-2\nctl\nstatus\n--state\nidle\n--message\nTask finished\n"
        );
    }

    #[test]
    fn manual_hooks_are_reused_per_event() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("cache");
        let exe = tmp.path().join("Portus");
        let mut settings = json!({"hooks": {}});
        for (event, args) in HOOKS {
            let cmd = format!("{} {args}", shell_words::quote(exe.to_str().unwrap()));
            settings["hooks"][event] =
                json!([{"matcher": "", "hooks": [{"type": "command", "command": cmd}]}]);
            let dirs = prepare_plugin(&cache, &exe, &settings, None).unwrap();
            if event == "Notification" {
                let plugin = manifest(Path::new(&dirs.unwrap()));
                assert!(plugin["hooks"].get("Notification").is_none());
                assert!(plugin["hooks"]["Stop"].is_array());
            } else {
                assert_eq!(dirs, None);
            }
        }
    }
}
