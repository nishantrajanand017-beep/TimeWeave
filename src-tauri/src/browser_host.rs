//! Browser integration plumbing for the desktop app (Windows).
//!
//! * **Host mode.** Chrome starts this executable with the extension origin
//!   as first argument (`chrome-extension://<id>/`). `main` then calls
//!   [`run_host`] instead of opening a window: stdin/stdout carry native
//!   messages, which are forwarded to the running app over a named pipe.
//! * **App side.** While the integration is enabled the app serves that pipe
//!   ([`start_pipe`]) and keeps the Chrome host registration current
//!   ([`register`]). Disabling stops the pipe and removes the registration.

use std::path::{Path, PathBuf};

use dtm_browser::{HOST_NAME, extension_origin};

/// Pipe name suffix for the browser integration.
const PIPE: &str = "browser";
/// Manifest file name inside `<app data>/browser/`.
const MANIFEST: &str = "app.digitaltimemachine.browser.json";

/// Whether the command line is Chrome starting us as a native host.
pub fn host_origin_from_args() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|a| a.starts_with("chrome-extension://"))
}

/// Run as native-messaging host; returns the exit code.
#[cfg(windows)]
pub fn run_host(origin: &str) -> i32 {
    use dtm_platform::windows::pipe;
    let Ok(me) = std::env::current_exe() else {
        return 1;
    };
    let name = pipe::pipe_name(PIPE);
    dtm_browser::native::run_host(
        origin,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        || pipe::connect(&name, &me).map(|f| Box::new(f) as Box<dyn dtm_browser::native::AppLink>),
    )
}

#[cfg(not(windows))]
pub fn run_host(_origin: &str) -> i32 {
    1
}

fn manifest_path(data_dir: &Path) -> PathBuf {
    data_dir.join("browser").join(MANIFEST)
}

/// The host manifest Chrome reads: only our extension may start the host.
fn manifest_json(exe: &Path) -> String {
    let value = serde_json::json!({
        "name": HOST_NAME,
        "description": "Digital Time Machine browser activity (local only)",
        "path": exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": [extension_origin()],
    });
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// Write the manifest and register it with Chrome (per user).
#[cfg(windows)]
pub fn register(data_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate the app: {e}"))?;
    let path = manifest_path(data_dir);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, manifest_json(&exe))
        .map_err(|e| format!("cannot write the host manifest: {e}"))?;
    dtm_platform::windows::registry::register_chrome_host(HOST_NAME, &path)
        .map_err(|e| format!("cannot register with Chrome: {e}"))
}

/// Remove the Chrome registration and the manifest.
#[cfg(windows)]
pub fn unregister(data_dir: &Path) -> Result<(), String> {
    dtm_platform::windows::registry::unregister_chrome_host(HOST_NAME)
        .map_err(|e| format!("cannot remove the Chrome registration: {e}"))?;
    match std::fs::remove_file(manifest_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove the host manifest: {e}")),
    }
}

/// Whether Chrome would start this executable as the host.
#[cfg(windows)]
pub fn is_registered(data_dir: &Path) -> bool {
    let expected = manifest_path(data_dir);
    let Some(registered) = dtm_platform::windows::registry::chrome_host_manifest(HOST_NAME) else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    registered == expected
        && std::fs::read_to_string(&expected)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .is_some_and(|v| v["path"].as_str() == Some(&*exe.to_string_lossy()))
}

#[cfg(windows)]
pub type Pipe = dtm_platform::windows::pipe::PipeServer;

/// Serve the browser pipe; messages go to `handle`.
#[cfg(windows)]
pub fn start_pipe(handle: impl Fn(&str) -> String + Send + Sync + 'static) -> Result<Pipe, String> {
    use dtm_platform::windows::pipe;
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate the app: {e}"))?;
    pipe::PipeServer::start(&pipe::pipe_name(PIPE), exe, std::sync::Arc::new(handle))
        .map_err(|e| format!("cannot open the browser connection: {e}"))
}

#[cfg(not(windows))]
pub type Pipe = ();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_allows_only_our_extension() {
        let json: serde_json::Value =
            serde_json::from_str(&manifest_json(Path::new(r"C:\Apps\dtm.exe"))).unwrap();
        assert_eq!(json["name"], HOST_NAME);
        assert_eq!(json["type"], "stdio");
        assert_eq!(json["path"], r"C:\Apps\dtm.exe");
        assert_eq!(
            json["allowed_origins"],
            serde_json::json!([format!("chrome-extension://{}/", dtm_browser::EXTENSION_ID)])
        );
    }
}
