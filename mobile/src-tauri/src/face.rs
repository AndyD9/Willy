//! Face ID, ou le code du téléphone s'il n'est pas reconnu : un téléphone déverrouillé et volé ne
//! suffit pas à lancer une commande sur le Mac.

use tauri::AppHandle;

#[cfg(target_os = "ios")]
pub async fn confirm(app: &AppHandle, reason: String) -> Result<(), String> {
    use tauri_plugin_biometric::{AuthOptions, BiometricExt as _};
    let app = app.clone();
    let asked = tauri::async_runtime::spawn_blocking(move || {
        app.biometric().authenticate(reason, AuthOptions { allow_device_credential: true, ..Default::default() })
    });
    match asked.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!("Accord non donné : {e}")),
        Err(e) => Err(format!("Accord non donné : {e}")),
    }
}

/// L'essai sur un Mac n'a pas de Face ID.
#[cfg(not(target_os = "ios"))]
pub async fn confirm(_: &AppHandle, _: String) -> Result<(), String> {
    Ok(())
}
