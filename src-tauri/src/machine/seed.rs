//! Premier démarrage de la machine : la configuration cloud-init (`user-data`, `meta-data`),
//! posée sur une petite image ISO que l'image Debian lit au démarrage (source « NoCloud »).
//! L'ISO est faite par `hdiutil`, fourni avec macOS.
//!
//! Ce que fait cloud-init : un utilisateur `willy` (sudo sans mot de passe, pas de mot de passe
//! du tout), le bureau Xfce avec ouverture de session automatique, Chromium, la langue, le
//! clavier et le fuseau du Mac, les deux dossiers partagés, et les fichiers d'état que lit l'app.

use super::{BOOT_SCRIPT, STATE_BOOTED, STATE_INSTALLED, STATE_SEEN, TAG_EXCHANGE, TAG_SYSTEM};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// Dans la machine : le dossier partagé de l'app (fichiers d'état) et le dossier d'échange.
pub const GUEST_SYSTEM: &str = "/opt/willyagent";
pub const GUEST_EXCHANGE: &str = "/srv/echange";

/// Ce qui change d'un Mac à l'autre.
#[derive(Debug, Clone)]
pub struct Host {
    /// Disposition et variante xkb (`fr` et `mac` pour l'AZERTY du Mac).
    pub keyboard: (String, String),
    pub timezone: Option<String>,
}

impl Host {
    pub fn detect() -> Host {
        Host { keyboard: keyboard(&mac_layout().unwrap_or_default()), timezone: timezone() }
    }
}

/// Disposition xkb pour une disposition du Mac (`com.apple.keylayout.French`…). Les plus
/// courantes seulement ; QWERTY américain sinon, modifiable ensuite dans Xfce.
fn keyboard(mac: &str) -> (String, String) {
    let name = mac.rsplit('.').next().unwrap_or("");
    let (layout, variant) = match name {
        "French" | "French-numerical" => ("fr", "mac"),
        "French-PC" => ("fr", ""),
        "Swiss French" | "SwissFrench" => ("ch", "fr_mac"),
        "Belgian" => ("be", ""),
        "Canadian-CSA" | "Canadian" => ("ca", ""),
        "British" | "British-PC" => ("gb", "mac"),
        "German" => ("de", "mac"),
        "Spanish" | "Spanish-ISO" => ("es", "mac"),
        "Italian" | "Italian-Pro" => ("it", "mac"),
        _ => ("us", ""),
    };
    (layout.into(), variant.into())
}

/// Disposition du clavier en cours sur le Mac.
fn mac_layout() -> Option<String> {
    let out = std::process::Command::new("defaults")
        .args(["read", "com.apple.HIToolbox", "AppleCurrentKeyboardLayoutInputSourceID"])
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Fuseau du Mac (`Europe/Paris`), lu sur le lien `/etc/localtime`.
fn timezone() -> Option<String> {
    let target = std::fs::read_link("/etc/localtime").ok()?;
    let s = target.to_string_lossy();
    s.split_once("zoneinfo/").map(|(_, tz)| tz.to_string())
}

/// Script lancé à chaque démarrage, une fois lightdm parti (service `willyagent-etat`). L'app le
/// réécrit dans le dossier partagé avant chaque démarrage : il peut changer sans réinstaller la
/// machine. Il attend que la session Xfce de `willy` soit ouverte (deux minutes au plus) pour
/// écrire l'id du démarrage dans le fichier « bureau prêt ».
pub fn boot_script() -> String {
    format!(
        r#"#!/bin/sh
# Écrit par WillyAgent à chaque démarrage de la machine : ne pas modifier ici.
for i in $(seq 120); do
  pgrep -u willy -x xfce4-session >/dev/null && break
  sleep 1
done
pgrep -u willy -x xfce4-session >/dev/null || exit 1
cat /proc/sys/kernel/random/boot_id > {sys}/{booted}
"#,
        sys = GUEST_SYSTEM,
        booted = STATE_BOOTED,
    )
}

pub fn meta_data(instance_id: &str) -> String {
    format!("instance-id: {instance_id}\nlocal-hostname: willyagent\n")
}

pub fn user_data(host: &Host) -> String {
    let (layout, variant) = &host.keyboard;
    let timezone = host.timezone.as_deref().map(|tz| format!("timezone: {tz}\n")).unwrap_or_default();
    format!(
        r#"#cloud-config
hostname: willyagent
{timezone}locale: fr_FR.UTF-8
keyboard:
  layout: {layout}
  variant: "{variant}"
users:
  - name: willy
    gecos: WillyAgent
    shell: /bin/bash
    groups: [sudo, audio, video, netdev]
    sudo: "ALL=(ALL) NOPASSWD:ALL"
    lock_passwd: true
# À chaque démarrage, avant le reste : le dossier de l'app est monté et l'app sait que la
# machine a démarré.
bootcmd:
  - [sh, -c, "mkdir -p {sys} {ex} && (mountpoint -q {sys} || mount -t virtiofs {tag_sys} {sys}) && date -u +%FT%TZ > {sys}/{seen}"]
write_files:
  - path: /etc/lightdm/lightdm.conf.d/50-willyagent.conf
    content: |
      [Seat:*]
      autologin-user=willy
      autologin-session=xfce
  - path: /etc/systemd/system/willyagent-etat.service
    content: |
      [Unit]
      Description=WillyAgent : le bureau est prêt
      After=lightdm.service
      RequiresMountsFor={sys}
      [Service]
      Type=oneshot
      ExecStart=/bin/sh {sys}/{boot_script}
      [Install]
      WantedBy=graphical.target
package_update: true
packages:
  - xorg
  - xfce4
  - xfce4-terminal
  - lightdm
  - chromium
  - at-spi2-core
  - dbus-x11
  - fonts-noto-core
  - locales
runcmd:
  - [sh, -c, "grep -q '^{tag_sys} ' /etc/fstab || printf '%s\\n' '{tag_sys} {sys} virtiofs rw,nofail 0 0' '{tag_ex} {ex} virtiofs rw,nofail 0 0' >> /etc/fstab"]
  - [sh, -c, "mountpoint -q {ex} || mount {ex}; ln -sfn {ex} '/home/willy/Échange'; chown -h willy:willy '/home/willy/Échange'"]
  - [sh, -c, "grep -q console=hvc0 /etc/default/grub || sed -i 's/^GRUB_CMDLINE_LINUX=\"/&console=hvc0 /' /etc/default/grub; update-grub"]
  - [systemctl, daemon-reload]
  - [systemctl, enable, willyagent-etat.service]
  - [systemctl, set-default, graphical.target]
  - [sh, -c, "date -u +%FT%TZ > {sys}/{installed}"]
  - [systemctl, start, --no-block, lightdm.service, willyagent-etat.service]
"#,
        sys = GUEST_SYSTEM,
        ex = GUEST_EXCHANGE,
        tag_sys = TAG_SYSTEM,
        tag_ex = TAG_EXCHANGE,
        seen = STATE_SEEN,
        installed = STATE_INSTALLED,
        boot_script = BOOT_SCRIPT,
    )
}

/// Écrit la configuration dans `dir/seed/` et en fait `dir/seed.iso`, volume « cidata ».
pub fn build_iso(dir: &Path, host: &Host, instance_id: &str) -> Result<PathBuf> {
    let src = dir.join("seed");
    std::fs::create_dir_all(&src)?;
    std::fs::write(src.join("user-data"), user_data(host))?;
    std::fs::write(src.join("meta-data"), meta_data(instance_id))?;
    let iso = dir.join("seed.iso");
    std::fs::remove_file(&iso).ok();
    let out = std::process::Command::new("hdiutil")
        .args(["makehybrid", "-quiet", "-iso", "-joliet", "-default-volume-name", "cidata", "-o"])
        .arg(&iso)
        .arg(&src)
        .output()
        .context("hdiutil introuvable")?;
    if !out.status.success() {
        bail!("création de l'image de configuration : {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(iso)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_layouts_map_to_xkb() {
        let k = |s: &str| keyboard(s);
        assert_eq!(k("com.apple.keylayout.French"), ("fr".into(), "mac".into()));
        assert_eq!(k("com.apple.keylayout.French-PC"), ("fr".into(), "".into()));
        assert_eq!(k("com.apple.keylayout.ABC"), ("us".into(), "".into()));
        assert_eq!(k(""), ("us".into(), "".into()));
    }

    #[test]
    fn user_data_sets_up_desktop_shares_and_state_files() {
        let host = Host { keyboard: ("fr".into(), "mac".into()), timezone: Some("Europe/Paris".into()) };
        let u = user_data(&host);
        assert!(u.starts_with("#cloud-config\n"));
        assert!(u.contains("timezone: Europe/Paris\n"));
        assert!(u.contains("layout: fr\n") && u.contains("variant: \"mac\""));
        assert!(u.contains("autologin-user=willy"));
        for tag in [TAG_SYSTEM, TAG_EXCHANGE] {
            assert!(u.contains(&format!("{tag} ")), "partage {tag} monté");
        }
        // « bureau prêt » : écrit par le script de démarrage (voir le test suivant).
        for file in [STATE_SEEN, STATE_INSTALLED] {
            assert!(u.contains(&format!("{GUEST_SYSTEM}/{file}")), "fichier d'état {file}");
        }
        assert!(u.contains(&format!("ExecStart=/bin/sh {GUEST_SYSTEM}/{BOOT_SCRIPT}")));
        // Les montages sont ajoutés une fois, même si cloud-init rejoue (nouvel instance-id).
        assert!(u.contains("grep -q '^willyagent ' /etc/fstab ||"));
        // Pas de tabulation : YAML les refuse.
        assert!(!u.contains('\t'));
        let no_tz = user_data(&Host { timezone: None, ..host });
        assert!(!no_tz.contains("timezone:"));
    }

    #[test]
    fn boot_script_waits_for_the_desktop_session() {
        let b = boot_script();
        assert!(b.contains("pgrep -u willy -x xfce4-session"));
        assert!(b.contains(&format!("> {GUEST_SYSTEM}/{STATE_BOOTED}")));
    }

    #[test]
    fn iso_is_built_with_hdiutil() {
        let dir = std::env::temp_dir().join(format!("willyagent-seed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host { keyboard: ("us".into(), "".into()), timezone: None };
        let iso = build_iso(&dir, &host, "essai").unwrap();
        let bytes = std::fs::read(&iso).unwrap();
        // Descripteur de volume ISO 9660 au secteur 16, avec le nom du volume.
        assert_eq!(&bytes[32769..32774], b"CD001");
        assert!(bytes[32808..32840].starts_with(b"CIDATA") || bytes[32808..32840].starts_with(b"cidata"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
