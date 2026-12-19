use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gpui_terminal::PtyCommand;

use crate::settings::ShellSettings;

const INTEGRATION_VERSION: &str = "3";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Zsh,
    Bash,
    Fish,
}

impl ShellKind {
    pub fn detect(executable: &OsStr) -> Option<Self> {
        let name = Path::new(executable).file_name()?.to_str()?;
        let trimmed = name.strip_prefix('-').unwrap_or(name);
        match trimmed.to_ascii_lowercase().as_str() {
            "zsh" => Some(Self::Zsh),
            "bash" => Some(Self::Bash),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }
}

/// Ensures bundled shell integration scripts are materialized and wires the
/// environment / startup arguments for `command`. Returns the updated command
/// and `true` when this function already handled the shell's login argument
/// (e.g. bash `--init-file`).
pub fn apply(
    command: PtyCommand,
    executable: &OsStr,
    shell: &ShellSettings,
) -> (PtyCommand, bool) {
    let Some(kind) = ShellKind::detect(executable) else {
        return (command, false);
    };
    let dir = default_integration_dir();
    if ensure_scripts_in(&dir).is_err() {
        return (command, false);
    }
    apply_with_dir(command, kind, shell.login, &dir)
}

fn default_integration_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("portus")
        .join("shell-integration")
}

fn apply_with_dir(
    mut command: PtyCommand,
    kind: ShellKind,
    login: bool,
    dir: &Path,
) -> (PtyCommand, bool) {
    match kind {
        ShellKind::Zsh => {
            if let Some(orig) = std::env::var_os("ZDOTDIR") {
                command = command
                    .env("PORTUS_ZDOTDIR_WAS_SET", "1")
                    .env("PORTUS_ORIG_ZDOTDIR", orig);
            }
            command = command
                .env("PORTUS_SHELL_INTEGRATION_DIR", dir.as_os_str())
                .env("ZDOTDIR", dir.join("zsh").as_os_str());
            (command, false)
        }
        ShellKind::Bash => {
            // Bash ignores `--init-file` when `-l` is passed, so `portus.bash`
            // sources login profiles manually when `PORTUS_BASH_LOGIN=1`.
            if login {
                command = command.env("PORTUS_BASH_LOGIN", "1");
            }
            command = command
                .arg("--init-file")
                .arg(dir.join("bash").join("portus.bash").as_os_str());
            (command, true)
        }
        ShellKind::Fish => {
            let fish_data = dir.join("fish");
            let mut xdg = fish_data.into_os_string();
            xdg.push(":");
            match std::env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty()) {
                Some(existing) => xdg.push(existing),
                None => xdg.push("/usr/local/share:/usr/share"),
            }
            command = command.env("XDG_DATA_DIRS", xdg);
            (command, false)
        }
    }
}

pub fn ensure_scripts_in(base: &Path) -> io::Result<()> {
    let version_file = base.join(".version");
    let zsh_dir = base.join("zsh");
    let bash_dir = base.join("bash");
    let fish_dir = base.join("fish").join("vendor_conf.d");

    if fs::read_to_string(&version_file).ok().as_deref() == Some(INTEGRATION_VERSION)
        && zsh_dir.join(".zshrc").is_file()
        && bash_dir.join("portus.bash").is_file()
        && fish_dir.join("portus.fish").is_file()
    {
        return Ok(());
    }

    fs::create_dir_all(&zsh_dir)?;
    fs::create_dir_all(&bash_dir)?;
    fs::create_dir_all(&fish_dir)?;

    fs::write(zsh_dir.join(".zshenv"), ZSH_ZSHENV)?;
    fs::write(zsh_dir.join(".zprofile"), ZSH_ZPROFILE)?;
    fs::write(zsh_dir.join(".zshrc"), ZSH_ZSHRC)?;
    fs::write(zsh_dir.join(".zlogin"), ZSH_ZLOGIN)?;
    fs::write(bash_dir.join("portus.bash"), BASH_INIT)?;
    fs::write(fish_dir.join("portus.fish"), FISH_INIT)?;
    fs::write(version_file, INTEGRATION_VERSION)?;
    Ok(())
}

const ZSH_ZSHENV: &str = r#"# Portus shell integration: preserve user ZDOTDIR & source user .zshenv
if [ -n "${PORTUS_ZDOTDIR_WAS_SET:-}" ]; then
    export ZDOTDIR="$PORTUS_ORIG_ZDOTDIR"
else
    unset ZDOTDIR
fi
_portus_user_zdotdir="${ZDOTDIR:-$HOME}"
if [ -f "$_portus_user_zdotdir/.zshenv" ]; then
    builtin source "$_portus_user_zdotdir/.zshenv"
fi
if [[ -o interactive ]]; then
    if [ -n "${ZDOTDIR+x}" ]; then
        export PORTUS_ZDOTDIR_WAS_SET=1
        export PORTUS_ORIG_ZDOTDIR="$ZDOTDIR"
    else
        unset PORTUS_ZDOTDIR_WAS_SET PORTUS_ORIG_ZDOTDIR
    fi
    export ZDOTDIR="${PORTUS_SHELL_INTEGRATION_DIR}/zsh"
fi
unset _portus_user_zdotdir
"#;

const ZSH_ZPROFILE: &str = r#"# Portus shell integration: source user .zprofile
_portus_user_zdotdir="${PORTUS_ORIG_ZDOTDIR:-$HOME}"
if [ -f "$_portus_user_zdotdir/.zprofile" ]; then
    ZDOTDIR="$_portus_user_zdotdir" builtin source "$_portus_user_zdotdir/.zprofile"
fi
unset _portus_user_zdotdir
"#;

const ZSH_ZSHRC: &str = r#"# Portus shell integration: restore ZDOTDIR, source user .zshrc, install OSC 7/133
if [ -n "${PORTUS_ZDOTDIR_WAS_SET:-}" ]; then
    export ZDOTDIR="$PORTUS_ORIG_ZDOTDIR"
else
    unset ZDOTDIR
fi
_portus_user_zdotdir="${ZDOTDIR:-$HOME}"
if [ -f "$_portus_user_zdotdir/.zshrc" ]; then
    builtin source "$_portus_user_zdotdir/.zshrc"
fi
unset _portus_user_zdotdir PORTUS_ZDOTDIR_WAS_SET PORTUS_ORIG_ZDOTDIR

if [[ -o interactive ]] && [ -z "${PORTUS_SHELL_INTEGRATION_LOADED:-}" ]; then
    # Shell-local guard: never export it, or nested interactive zsh processes
    # (typing `zsh`) would inherit it and silently skip the integration.
    PORTUS_SHELL_INTEGRATION_LOADED=1
    autoload -Uz add-zsh-hook

    _portus_cmd_started=0
    _portus_urlencode() {
        emulate -L zsh
        setopt NO_MULTIBYTE
        local s="$1" out="" i ch hex
        for (( i = 1; i <= ${#s}; i++ )); do
            ch="${s[i]}"
            case "$ch" in
                [a-zA-Z0-9._~/-]) out+="$ch" ;;
                *)
                    printf -v hex '%%%02X' $(( #ch ))
                    out+="$hex"
                    ;;
            esac
        done
        print -rn -- "$out"
    }

    _portus_precmd() {
        local _portus_exit="$?"
        if (( _portus_cmd_started )); then
            printf '\e]133;D;%s\a' "$_portus_exit"
            _portus_cmd_started=0
        fi
        printf '\e]7;file://%s%s\a' "${HOST:-localhost}" "$(_portus_urlencode "$PWD")"
        printf '\e]133;A\a'
        local _portus_b=$'\e]133;B\a'
        if [[ "$PS1" != *"$_portus_b"* ]]; then
            PS1="${PS1}%{${_portus_b}%}"
        fi
    }

    _portus_preexec() {
        _portus_cmd_started=1
        printf '\e]133;C\a'
    }

    add-zsh-hook precmd _portus_precmd
    add-zsh-hook preexec _portus_preexec
fi
"#;

const ZSH_ZLOGIN: &str = r#"# Portus shell integration: fallback .zlogin forwarder
_portus_user_zdotdir="${ZDOTDIR:-$HOME}"
if [ -f "$_portus_user_zdotdir/.zlogin" ] && [ "$_portus_user_zdotdir" != "${PORTUS_SHELL_INTEGRATION_DIR:-}/zsh" ]; then
    builtin source "$_portus_user_zdotdir/.zlogin"
fi
unset _portus_user_zdotdir
"#;

const BASH_INIT: &str = r#"# Portus shell integration for bash
if [ -n "${PORTUS_BASH_LOGIN:-}" ]; then
    unset PORTUS_BASH_LOGIN
    [ -f /etc/profile ] && source /etc/profile
    if [ -f "$HOME/.bash_profile" ]; then
        source "$HOME/.bash_profile"
    elif [ -f "$HOME/.bash_login" ]; then
        source "$HOME/.bash_login"
    elif [ -f "$HOME/.profile" ]; then
        source "$HOME/.profile"
    fi
else
    [ -f /etc/bash.bashrc ] && source /etc/bash.bashrc
    [ -f "$HOME/.bashrc" ] && source "$HOME/.bashrc"
fi

case "$-" in
    *i*) ;;
    *) return ;;
esac

if [ -z "${PORTUS_SHELL_INTEGRATION_LOADED:-}" ]; then
    # Shell-local guard (not exported) so nested shells load it as well.
    PORTUS_SHELL_INTEGRATION_LOADED=1
    _portus_cmd_started=0
    _portus_at_prompt=0

    _portus_urlencode() {
        local LC_ALL=C
        local s="$1" out="" i=0 ch hex
        local len="${#s}"
        while [ "$i" -lt "$len" ]; do
            ch="${s:$i:1}"
            case "$ch" in
                [a-zA-Z0-9._~/-]) out+="$ch" ;;
                *)
                    printf -v hex '%%%02X' "'$ch"
                    out+="$hex"
                    ;;
            esac
            i=$((i + 1))
        done
        printf '%s' "$out"
    }

    # Runs first in PROMPT_COMMAND so `$?` is still the user's command status
    # even when the user's own PROMPT_COMMAND runs commands afterwards.
    _portus_precmd() {
        local _portus_exit="$?"
        if [ "$_portus_cmd_started" = 1 ]; then
            printf '\e]133;D;%s\a' "$_portus_exit"
            _portus_cmd_started=0
        fi
    }

    # Runs last in PROMPT_COMMAND so themes that rewrite PS1 in their own
    # PROMPT_COMMAND have finished before the prompt-end marker is appended.
    _portus_prompt() {
        printf '\e]7;file://%s%s\a' "${HOSTNAME:-localhost}" "$(_portus_urlencode "$PWD")"
        printf '\e]133;A\a'
        local _portus_b=$'\e]133;B\a'
        if [[ "$PS1" != *"$_portus_b"* ]]; then
            PS1="${PS1}\[${_portus_b}\]"
        fi
        _portus_at_prompt=1
    }

    _portus_preexec() {
        if [ -n "${COMP_LINE:-}" ]; then
            return
        fi
        if [ "$_portus_at_prompt" = 1 ]; then
            _portus_at_prompt=0
            _portus_cmd_started=1
            printf '\e]133;C\a'
        fi
    }

    if [ -n "${bash_preexec_imported:-}" ]; then
        # bash-preexec owns the single DEBUG trap; join its hook arrays instead
        # of replacing the trap (it preserves `$?` for precmd functions).
        precmd_functions+=(_portus_precmd _portus_prompt)
        preexec_functions+=(_portus_preexec)
    else
        if declare -p PROMPT_COMMAND 2>/dev/null | grep -q 'declare -a'; then
            PROMPT_COMMAND=(_portus_precmd "${PROMPT_COMMAND[@]}" _portus_prompt)
        else
            PROMPT_COMMAND="_portus_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}; _portus_prompt"
        fi
        trap '_portus_preexec' DEBUG
    fi
fi
"#;

const FISH_INIT: &str = r#"# Portus shell integration for fish
status is-interactive; or exit

if not set -q PORTUS_SHELL_INTEGRATION_LOADED
    # Global but unexported so nested fish sessions load the integration too.
    set -g PORTUS_SHELL_INTEGRATION_LOADED 1
    set -g __portus_cmd_started 0

    function __portus_postexec --on-event fish_postexec
        set -l last_status $status
        if test "$__portus_cmd_started" = 1
            printf '\e]133;D;%s\a' "$last_status"
            set -g __portus_cmd_started 0
        end
    end

    function __portus_prompt --on-event fish_prompt
        set -l host (hostname 2>/dev/null; or echo localhost)
        set -l encoded (string escape --style=url -- "$PWD" | string replace -a '%2F' '/')
        printf '\e]7;file://%s%s\a' "$host" "$encoded"
        printf '\e]133;A\a'
    end

    function __portus_preexec --on-event fish_preexec
        set -g __portus_cmd_started 1
        printf '\e]133;C\a'
    end
end
"#;

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::Command;

    use gpui_terminal::PtyCommand;

    use super::{ShellKind, apply_with_dir, ensure_scripts_in};

    #[test]
    fn detects_supported_shells_from_executable_path() {
        assert_eq!(ShellKind::detect(OsStr::new("/bin/zsh")), Some(ShellKind::Zsh));
        assert_eq!(ShellKind::detect(OsStr::new("-zsh")), Some(ShellKind::Zsh));
        assert_eq!(ShellKind::detect(OsStr::new("/opt/homebrew/bin/bash")), Some(ShellKind::Bash));
        assert_eq!(ShellKind::detect(OsStr::new("fish")), Some(ShellKind::Fish));
        assert_eq!(ShellKind::detect(OsStr::new("/bin/sh")), None);
    }

    #[test]
    fn materializes_scripts_and_validates_zsh_and_bash_syntax() {
        let dir = tempfile::tempdir().unwrap();
        ensure_scripts_in(dir.path()).unwrap();
        assert!(dir.path().join(".version").is_file());
        assert!(dir.path().join("zsh/.zshenv").is_file());
        assert!(dir.path().join("zsh/.zprofile").is_file());
        assert!(dir.path().join("zsh/.zshrc").is_file());
        assert!(dir.path().join("zsh/.zlogin").is_file());
        assert!(dir.path().join("bash/portus.bash").is_file());
        assert!(dir.path().join("fish/vendor_conf.d/portus.fish").is_file());

        if Path::new("/bin/zsh").exists() {
            for file in ["zsh/.zshenv", "zsh/.zprofile", "zsh/.zshrc", "zsh/.zlogin"] {
                let status = Command::new("/bin/zsh")
                    .arg("-n")
                    .arg(dir.path().join(file))
                    .status()
                    .unwrap();
                assert!(status.success(), "zsh -n failed for {file}");
            }
        }
        if Path::new("/bin/bash").exists() {
            let status = Command::new("/bin/bash")
                .arg("-n")
                .arg(dir.path().join("bash/portus.bash"))
                .status()
                .unwrap();
            assert!(status.success(), "bash -n failed for portus.bash");
        }
    }

    #[test]
    fn osc133_b_marker_uses_real_escape_bytes_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        ensure_scripts_in(dir.path()).unwrap();

        if Path::new("/bin/zsh").exists() {
            let out = Command::new("/bin/zsh")
                .args([
                    "-fc",
                    r#"
                    PS1="%~ > "
                    _portus_b=$'\e]133;B\a'
                    if [[ "$PS1" != *"$_portus_b"* ]]; then PS1="${PS1}%{${_portus_b}%}"; fi
                    if [[ "$PS1" != *"$_portus_b"* ]]; then PS1="${PS1}%{${_portus_b}%}"; fi
                    printf '%s' "$PS1"
                    "#,
                ])
                .output()
                .unwrap();
            assert!(out.status.success());
            let ps1 = String::from_utf8(out.stdout).unwrap();
            assert!(!ps1.contains(r"\e"), "unexpected literal \\e in zsh PS1: {ps1:?}");
            assert!(!ps1.contains(r"\a"), "unexpected literal \\a in zsh PS1: {ps1:?}");
            assert_eq!(ps1.matches("\x1b]133;B\x07").count(), 1, "PS1={ps1:?}");
        }

        if Path::new("/bin/bash").exists() {
            let out = Command::new("/bin/bash")
                .args([
                    "-c",
                    r#"
                    PS1="$ "
                    _portus_b=$'\e]133;B\a'
                    if [[ "$PS1" != *"$_portus_b"* ]]; then PS1="${PS1}\[${_portus_b}\]"; fi
                    if [[ "$PS1" != *"$_portus_b"* ]]; then PS1="${PS1}\[${_portus_b}\]"; fi
                    printf '%s' "$PS1"
                    "#,
                ])
                .output()
                .unwrap();
            assert!(out.status.success());
            let ps1 = String::from_utf8(out.stdout).unwrap();
            assert!(!ps1.contains(r"\e"), "unexpected literal \\e in bash PS1: {ps1:?}");
            assert!(!ps1.contains(r"\a"), "unexpected literal \\a in bash PS1: {ps1:?}");
            assert_eq!(ps1.matches("\x1b]133;B\x07").count(), 1, "PS1={ps1:?}");
        }

        // Also assert the materialized scripts themselves don't contain literal `\e]133;B\a`
        // inside PS1 assignments.
        let zsh_rc = std::fs::read_to_string(dir.path().join("zsh/.zshrc")).unwrap();
        let bash_rc = std::fs::read_to_string(dir.path().join("bash/portus.bash")).unwrap();
        assert!(!zsh_rc.contains(r"%{\e]133;B\a%}"));
        assert!(!bash_rc.contains(r"\[\e]133;B\a\]"));
        assert!(zsh_rc.contains(r#"local _portus_b=$'\e]133;B\a'"#));
        assert!(bash_rc.contains(r#"local _portus_b=$'\e]133;B\a'"#));
    }

    /// Marks emitted by a real interactive bash that sourced the integration
    /// script, with OSC 7 reports stripped: e.g. ["A", "B", "C", "D;1"].
    fn bash_marks_with_rc(home: &Path, dir: &Path, commands: &str) -> Vec<String> {
        // Prompts go to stderr while hook output goes to stdout, so merge
        // both streams to keep the marks in emission order.
        let mut child = Command::new("sh")
            .args([
                "-c",
                "exec \"$@\" 2>&1",
                "sh",
                "/bin/bash",
                "--init-file",
                dir.join("bash/portus.bash").to_str().unwrap(),
                "-i",
            ])
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .env("TERM", "xterm-256color")
            .env("PORTUS_SHELL_INTEGRATION_DIR", dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(commands.as_bytes())
                .and_then(|_| stdin.write_all(b"exit\n"))
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "bash exited with {out:?}");
        let bytes = out.stdout;
        let mut marks = Vec::new();
        let mut i = 0;
        while let Some(start) = bytes[i..].windows(6).position(|w| w == b"\x1b]133;") {
            let begin = i + start + 6;
            let end = bytes[begin..]
                .iter()
                .position(|&b| b == 0x07)
                .map(|offset| begin + offset)
                .unwrap_or(bytes.len());
            marks.push(String::from_utf8_lossy(&bytes[begin..end]).into_owned());
            i = end;
        }
        marks
    }

    #[test]
    fn bash_command_marks_stay_aligned_when_users_define_prompt_command() {
        if !Path::new("/bin/bash").exists() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        // A user PROMPT_COMMAND that runs commands and fails must not move the
        // command-start mark, flip the reported exit status, or delay it.
        std::fs::write(
            home.path().join(".bashrc"),
            "PROMPT_COMMAND=\"false; true\"\n",
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        ensure_scripts_in(dir.path()).unwrap();

        let marks = bash_marks_with_rc(home.path(), dir.path(), "false\ntrue\n");
        assert_eq!(
            marks,
            ["A", "B", "C", "D;1", "A", "B", "C", "D;0", "A", "B", "C"],
            "expected C only when a command starts and D to carry its exit status"
        );
    }

    #[test]
    fn loaded_guard_stays_shell_local_for_nested_shells() {
        let dir = tempfile::tempdir().unwrap();
        ensure_scripts_in(dir.path()).unwrap();
        for (file, exported) in [
            ("zsh/.zshrc", "export PORTUS_SHELL_INTEGRATION_LOADED"),
            ("bash/portus.bash", "export PORTUS_SHELL_INTEGRATION_LOADED"),
            ("fish/vendor_conf.d/portus.fish", "set -gx PORTUS_SHELL_INTEGRATION_LOADED"),
        ] {
            let script = std::fs::read_to_string(dir.path().join(file)).unwrap();
            assert!(script.contains("PORTUS_SHELL_INTEGRATION_LOADED"), "{file}");
            assert!(!script.contains(exported), "{file} exports the guard");
        }
    }

    #[test]
    fn apply_with_dir_handles_login_flag_only_for_bash() {
        let dir = tempfile::tempdir().unwrap();
        ensure_scripts_in(dir.path()).unwrap();

        let zsh_cmd = PtyCommand::new("/bin/zsh");
        assert!(!apply_with_dir(zsh_cmd, ShellKind::Zsh, true, dir.path()).1);

        let bash_cmd = PtyCommand::new("/bin/bash");
        assert!(apply_with_dir(bash_cmd, ShellKind::Bash, true, dir.path()).1);

        let fish_cmd = PtyCommand::new("fish");
        assert!(!apply_with_dir(fish_cmd, ShellKind::Fish, true, dir.path()).1);
    }
}
