//! Launching external programs (PSADT, PowerShell, editors, Explorer, ...).
//!
//! Elevated launches use `Start-Process -Verb RunAs` via an *encoded* PowerShell
//! command, which avoids every command-line quoting pitfall and needs no unsafe
//! Win32 FFI.

use anyhow::{anyhow, bail, Result};

pub use de_core::ps::*;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn powershell_command(script: &str, hidden: bool) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NoLogo", "-ExecutionPolicy", "Bypass"]);
    if hidden {
        cmd.args(["-WindowStyle", "Hidden"]);
    }
    cmd.args(["-EncodedCommand", &encode_ps(script)]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if hidden {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
    }
    cmd
}

fn ensure_windows() -> Result<()> {
    if cfg!(windows) {
        Ok(())
    } else {
        bail!("This feature requires Windows.")
    }
}

/// Run a hidden PowerShell script without waiting for it.
pub fn spawn_powershell_hidden(script: &str) -> Result<()> {
    ensure_windows()?;
    powershell_command(script, true).spawn().map(|_| ()).map_err(|e| anyhow!("Can't start PowerShell: {e}"))
}

/// Run a hidden PowerShell script and capture stdout/stderr (blocking).
pub fn run_powershell_capture(script: &str) -> Result<(i32, String)> {
    ensure_windows()?;
    let out = powershell_command(script, true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| anyhow!("Can't start PowerShell: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        text.push('\n');
        text.push_str(&err);
    }
    Ok((out.status.code().unwrap_or(-1), text))
}

/// Start a program elevated (UAC prompt), like `ShellExecute(..., "RunAs", ...)`.
pub fn run_elevated(file: &Path, args: &str, working_dir: &Path) -> Result<()> {
    let mut script = format!(
        "Start-Process -FilePath {} -WorkingDirectory {} -Verb RunAs",
        ps_quote(&file.to_string_lossy()),
        ps_quote(&working_dir.to_string_lossy())
    );
    if !args.trim().is_empty() {
        script.push_str(&format!(" -ArgumentList {}", ps_quote(args)));
    }
    spawn_powershell_hidden(&script)
}

/// Run a program by name (resolved via PATH, including .cmd shims like `code`).
pub fn run_program(program: &str, file_arg: &Path) -> Result<()> {
    let script = format!(
        "Start-Process -FilePath {} -ArgumentList {}",
        ps_quote(program),
        ps_quote(&format!("\"{}\"", file_arg.to_string_lossy()))
    );
    spawn_powershell_hidden(&script)
}

pub fn open_path(path: &Path) -> Result<()> {
    if !path.exists() {
        bail!("The path does not exist: {}", path.display());
    }
    open::that_detached(path).map_err(|e| anyhow!("Can't open {}: {e}", path.display()))
}

pub fn open_url(url: &str) -> Result<()> {
    open::that_detached(url).map_err(|e| anyhow!("Can't open {url}: {e}"))
}

/// PowerShell console (elevated) in the project folder.
pub fn powershell_here(folder: &Path) -> Result<()> {
    let inner = format!("Set-Location -LiteralPath {}", ps_quote(&folder.to_string_lossy()));
    let args = format!("-NoExit -EncodedCommand {}", encode_ps(&inner));
    run_elevated(Path::new("powershell.exe"), &args, folder)
}

/// Read MSI properties with the bundled `Scripts/Read-Msi.ps1` (blocking).
pub fn read_msi(scripts_dir: &Path, msi: &Path) -> Result<MsiInfo> {
    let script = format!(
        "& {} -FilePath {}",
        ps_quote(&scripts_dir.join("Read-Msi.ps1").to_string_lossy()),
        ps_quote(&msi.to_string_lossy())
    );
    let (code, out) = run_powershell_capture(&script)?;
    let mut info = MsiInfo::default();
    for line in out.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("Productmanufacturer:") {
            info.manufacturer = v.trim().into();
        } else if let Some(v) = line.strip_prefix("Productname:") {
            info.product_name = v.trim().into();
        } else if let Some(v) = line.strip_prefix("Productcode:") {
            info.product_code = v.trim().into();
        } else if let Some(v) = line.strip_prefix("Productversion:") {
            info.product_version = v.trim().into();
        }
    }
    if code != 0 && info.product_code.is_empty() {
        bail!("Reading the MSI failed:\n{out}");
    }
    Ok(info)
}

/// Start `powershell.exe` with its own, visible console window.
///
/// Spawning a console program directly from this GUI program (which has no
/// console) hands it invalid standard handles: the window would flash and close
/// immediately and `Pause` / `Read-Host` would not work. `Start-Process` creates the
/// new console properly, like PureBasic's RunProgram did.
fn start_visible_powershell(arguments: &str, working_dir: &Path) -> Result<()> {
    let script = format!(
        "Start-Process -FilePath 'powershell.exe' -ArgumentList {} -WorkingDirectory {}",
        ps_quote(arguments),
        ps_quote(&working_dir.to_string_lossy())
    );
    spawn_powershell_hidden(&script)
}

/// Run a plugin script in a visible PowerShell window.
pub fn run_plugin(script: &Path, project_folder: &Path) -> Result<()> {
    ensure_windows()?;
    if !script.is_file() {
        bail!("The plugin script was not found: {}", script.display());
    }
    let working_dir = script.parent().unwrap_or(project_folder);
    start_visible_powershell(&plugin_arguments(script, project_folder), working_dir)
        .map_err(|e| anyhow!("Can't start the plugin: {e}"))
}

/// Start the generated "Run on Remote Machine" controller in a visible PowerShell window.
pub fn run_remote_controller(script: &Path) -> Result<()> {
    ensure_windows()?;
    let args = format!("-NoLogo -NoProfile -ExecutionPolicy Bypass -File {}", win_quote_arg(&script.to_string_lossy()));
    start_visible_powershell(&args, script.parent().unwrap_or(script))
        .map_err(|e| anyhow!("Can't start PowerShell: {e}"))
}

/// Interactive PSADT command help console (`Scripts/PSADT4-HelpConsole.ps1`).
pub fn help_console(root: &Path) -> Result<()> {
    ensure_windows()?;
    let script = root.join("Scripts").join("PSADT4-HelpConsole.ps1");
    let args = format!("-NoLogo -ExecutionPolicy Bypass -File {}", win_quote_arg(&script.to_string_lossy()));
    start_visible_powershell(&args, root).map_err(|e| anyhow!("Can't start PowerShell: {e}"))
}

/// Parse PowerShell snippets with the real PowerShell parser (Windows only).
/// Input: (key, code). Output: (key, line, message) for every syntax error.
pub fn powershell_syntax_check(items: &[(i64, String)]) -> Result<Vec<(i64, u32, String)>> {
    ensure_windows()?;
    let base = std::env::temp_dir().join(format!("de-syntax-{}", std::process::id()));
    let input = base.with_extension("in.json");
    let output = base.with_extension("out.json");
    let _ = std::fs::remove_file(&output);
    write_syntax_input(&input, items)?;
    let res = run_powershell_capture(&syntax_check_script(&input, &output));
    let result = std::fs::read(&output);
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);
    let (code, console) = res?;
    match result {
        Ok(bytes) => parse_syntax_output(&bytes),
        Err(_) => bail!("PowerShell syntax check failed (exit {code}): {}", console.trim()),
    }
}

/// Write `Windows Sandbox.wsb` into the project folder and launch it.
pub fn start_sandbox(template: &Path, project_folder: &Path) -> Result<()> {
    ensure_windows()?;
    let tpl = std::fs::read_to_string(template)
        .map_err(|e| anyhow!("Can't read the Windows Sandbox template {}: {e}", template.display()))?;
    let content = render_sandbox_wsb(&tpl, project_folder);
    let wsb = project_folder.join("Windows Sandbox.wsb");
    std::fs::write(&wsb, content)?;
    open::that_detached(&wsb).map_err(|e| anyhow!("Can't start Windows Sandbox: {e}"))
}

/// Collect `*.exe` names (without extension) below a folder, comma separated.
pub fn executables_list(folder: &Path) -> String {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().map(|x| x.eq_ignore_ascii_case("exe")).unwrap_or(false) {
                if let Some(stem) = p.file_stem() {
                    out.push(stem.to_string_lossy().to_string());
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(folder, &mut v);
    v.join(",")
}
