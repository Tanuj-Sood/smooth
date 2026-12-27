//! Smooth X WinRust one-install pack.
//! Per-user, no admin, no services, no IFEO, no auto-update.
//! Payload sits beside this exe: smooth.exe + tools/*.exe + licences/.
//! Smooth fixes are untouched; WinRust tools are separate processes.
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const TOOLS: &[&str] = &["rust-explorer.exe", "wiztree.exe", "photoview.exe", "rtaskmgr-win32.exe", "rs-du.exe", "rust-settings.exe", "rs.exe", "rs-launcher.exe"];

fn home() -> PathBuf {
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(env::temp_dir);
    local.join("Programs").join("Smooth")
}

fn sibling() -> PathBuf {
    env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

fn copy_if(from: &Path, to: &Path) -> std::io::Result<bool> {
    if !from.exists() {
        return Ok(false);
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    // Keep previous generation for rollback.
    if to.exists() {
        let backup = home().join("backup").join(to.file_name().unwrap_or_default());
        if let Some(parent) = backup.parent() {
            fs::create_dir_all(parent)?;
        }
        let _ = fs::copy(to, &backup);
    }
    fs::copy(from, to)?;
    Ok(true)
}

fn install() -> std::io::Result<()> {
    let src = sibling();
    let dst = home();
    fs::create_dir_all(dst.join("tools"))?;
    let mut installed = Vec::new();
    if copy_if(&src.join("smooth.exe"), &dst.join("smooth.exe"))? {
        installed.push("smooth.exe".to_string());
    }
    for tool in TOOLS {
        if copy_if(&src.join("tools").join(tool), &dst.join("tools").join(tool))? {
            installed.push((*tool).to_string());
        }
    }
    // Licences/notices always travel with the pack.
    let lic_src = src.join("licences");
    if lic_src.exists() {
        for entry in fs::read_dir(&lic_src)? {
            let entry = entry?;
            let _ = copy_if(&entry.path(), &dst.join("licences").join(entry.file_name()));
        }
    }
    // Search hotkeys: Smooth owns Win keys; file search is Alt+Space only.
    if let Some(appdata) = env::var_os("APPDATA").map(PathBuf::from) {
        let dir = appdata.join("WinRust");
        fs::create_dir_all(&dir)?;
        let shortcuts = dir.join("shortcuts.txt");
        if !shortcuts.exists() {
            fs::write(&shortcuts, "search.open=Alt+Space\nsearch.win_s=none\nsearch.run=none\n")?;
        }
    }
    let journal = format!("{{\"pack\":\"smoothxwinrust\",\"installed\":{:?},\"admin\":false,\"services\":false,\"ifeo\":false,\"auto_update\":false}}\n", installed);
    fs::write(dst.join("pack.json"), journal)?;
    println!("Installed {} files to {}", installed.len(), dst.display());
    println!("Next: run smooth.exe --install, then test Muse pinned/search/desktop launch.");
    println!("Rollback: smoothxwinrust-setup --rollback (restores backup/, removes tools).");
    Ok(())
}

fn rollback() -> std::io::Result<()> {
    let dst = home();
    let backup = dst.join("backup");
    if backup.exists() {
        for entry in fs::read_dir(&backup)? {
            let entry = entry?;
            let _ = fs::copy(entry.path(), dst.join(entry.file_name()));
        }
    }
    let tools = dst.join("tools");
    if tools.exists() {
        fs::remove_dir_all(&tools)?;
    }
    let _ = fs::remove_file(dst.join("pack.json"));
    println!("Rolled back. Smooth config in %LOCALAPPDATA%\\Smooth was not touched.");
    Ok(())
}

fn main() -> ExitCode {
    let arg = env::args().nth(1).unwrap_or_else(|| "--install".into());
    let result = match arg.as_str() {
        "--install" => install(),
        "--rollback" | "--uninstall" => rollback(),
        "--version" => {
            println!("smoothxwinrust-setup {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("usage: smoothxwinrust-setup [--install|--rollback|--version]");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TOOLS;

    #[test]
    fn excluded_components_never_ship() {
        for banned in ["purge.exe", "topbar.exe", "reshell.exe", "debloat.exe", "wintools.exe"] {
            assert!(!TOOLS.contains(&banned), "{banned} must stay excluded");
        }
    }
}
