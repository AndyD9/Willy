//! Premier démarrage de la machine : la configuration cloud-init (`user-data`, `meta-data`),
//! posée sur une petite image ISO que l'image Debian lit au démarrage (source « NoCloud »).
//! L'ISO est faite par `hdiutil`, fourni avec macOS.
//!
//! Ce que fait cloud-init : un utilisateur `willy` (sudo sans mot de passe, pas de mot de passe
//! du tout), le bureau Xfce avec ouverture de session automatique, Chromium, la langue, le
//! clavier et le fuseau du Mac, les deux dossiers partagés, et les fichiers d'état que lit l'app.

use super::guest::{PACKAGES as GUEST_PACKAGES, SCRIPT_NAME as GUEST_SCRIPT};
use super::{BOOT_SCRIPT, STATE_BOOTED, STATE_INSTALLED, STATE_SEEN, TAG_EXCHANGE, TAG_MEMORY, TAG_SYSTEM};
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// Dans la machine : le dossier partagé de l'app (fichiers d'état) et le dossier d'échange.
pub const GUEST_SYSTEM: &str = "/opt/willyagent";
pub const GUEST_EXCHANGE: &str = "/srv/echange";
/// La mémoire de l'agent, montée à chaque démarrage (une machine d'avant elle l'a aussi).
pub const GUEST_MEMORY: &str = "/home/willy/memoire";

/// Ce qui change d'un Mac à l'autre.
#[derive(Debug, Clone)]
pub struct Host {
    /// Disposition et variante xkb (`fr` et `mac` pour l'AZERTY du Mac).
    pub keyboard: (String, String),
    /// Langue et région du Mac, au format glibc : `fr_FR.UTF-8`.
    pub locale: String,
    pub timezone: Option<String>,
}

impl Host {
    pub fn detect() -> Host {
        Host { keyboard: keyboard(&mac_layout().unwrap_or_default()), locale: locale(&mac_locale().unwrap_or_default()), timezone: timezone() }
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

/// Une préférence du Mac lue par `defaults read`.
fn defaults(domain: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("defaults").args(["read", domain, key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Disposition du clavier en cours sur le Mac.
fn mac_layout() -> Option<String> {
    defaults("com.apple.HIToolbox", "AppleCurrentKeyboardLayoutInputSourceID")
}

/// Langue et région du Mac (`fr_FR`, parfois suivi de `@rg=…`).
fn mac_locale() -> Option<String> {
    defaults("-g", "AppleLocale")
}

/// Nom glibc pour une langue du Mac : `fr_FR` donne `fr_FR.UTF-8`, une langue sans région prend
/// sa région la plus courante. Anglais américain si rien n'est lu. Une combinaison que Debian ne
/// connaît pas (`en_FR`) est écartée dans la machine, qui reste alors en anglais.
fn locale(mac: &str) -> String {
    let base = mac.split('@').next().unwrap_or("").trim();
    let base = match base.split_once('_') {
        Some((lang, region)) if !lang.is_empty() && !region.is_empty() => format!("{lang}_{region}"),
        _ if base == "en" || base.is_empty() => "en_US".into(),
        _ => format!("{base}_{}", base.to_uppercase()),
    };
    format!("{base}.UTF-8")
}

/// Fuseau du Mac (`Europe/Paris`), lu sur le lien `/etc/localtime`.
fn timezone() -> Option<String> {
    let target = std::fs::read_link("/etc/localtime").ok()?;
    let s = target.to_string_lossy();
    s.split_once("zoneinfo/").map(|(_, tz)| tz.to_string())
}

/// Script lancé à chaque démarrage, une fois lightdm parti (service `willyagent-etat`, en root).
/// Il met d'abord la machine dans la langue du Mac : cloud-init la règle avant d'avoir installé
/// de quoi la générer. Si elle change, la session est rouverte pour la prendre.
/// L'app le réécrit dans le dossier partagé avant chaque démarrage, avec `willy-guest` : les deux
/// peuvent changer sans réinstaller la machine. Il installe ce qui manque à `willy-guest` (une
/// machine d'avant lui), le (re)lance comme service, puis attend que la session Xfce de `willy`
/// soit ouverte (deux minutes au plus) pour écrire l'id du démarrage dans le fichier « bureau prêt ».
pub fn boot_script(host: &Host) -> String {
    format!(
        r#"#!/bin/sh
# Écrit par WillyAgent à chaque démarrage de la machine : ne pas modifier ici.
if grep -q "^{locale} " /usr/share/i18n/SUPPORTED && ! grep -qx "LANG={locale}" /etc/default/locale; then
  sed -i "s/^# *{locale} /{locale} /" /etc/locale.gen
  grep -q "^{locale} " /etc/locale.gen || echo "{locale} UTF-8" >> /etc/locale.gen
  locale-gen && update-locale LANG={locale} && relogin=1
fi
if ! dpkg -s {packages} >/dev/null 2>&1; then
  apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q {packages}
fi
# Tout passe par le proxy de l'app (willy-guest), qui tient le journal du réseau.
if ! grep -qx "https_proxy={proxy}" /etc/environment; then
  sed -i '/^[A-Za-z_]*_proxy=/Id' /etc/environment
  for v in http_proxy https_proxy HTTP_PROXY HTTPS_PROXY; do echo "$v={proxy}" >> /etc/environment; done
  for v in no_proxy NO_PROXY; do echo "$v=localhost,127.0.0.1,::1" >> /etc/environment; done
  relogin=1
fi
# La mémoire de l'agent, gardée sur le Mac, et les dossiers du Mac qu'on lui donne.
mkdir -p {memory} {mac} && chown willy:willy {memory} {mac}
mountpoint -q {memory} || mount -t virtiofs {tag_memory} {memory}
mountpoint -q {mac} || mount -t virtiofs {tag_mac} {mac}
printf 'Acquire::http::Proxy "{proxy}";\nAcquire::https::Proxy "{proxy}";\n' > /etc/apt/apt.conf.d/90willyagent-proxy
[ -n "$relogin" ] && systemctl restart lightdm.service
cat > /etc/systemd/system/willy-guest.service <<'UNIT'
[Unit]
Description=WillyAgent : willy-guest
RequiresMountsFor={sys}
[Service]
User=willy
WorkingDirectory=/home/willy
ExecStart=/usr/bin/python3 {sys}/{guest}
Restart=always
RestartSec=1
[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable willy-guest.service
systemctl restart willy-guest.service
for i in $(seq 120); do
  pgrep -u willy -x xfce4-session >/dev/null && break
  sleep 1
done
pgrep -u willy -x xfce4-session >/dev/null || exit 1
cat /proc/sys/kernel/random/boot_id > {sys}/{booted}
"#,
        sys = GUEST_SYSTEM,
        booted = STATE_BOOTED,
        guest = GUEST_SCRIPT,
        packages = GUEST_PACKAGES.join(" "),
        locale = host.locale,
        proxy = super::network::GUEST_PROXY,
        memory = GUEST_MEMORY,
        tag_memory = TAG_MEMORY,
        mac = super::folders::GUEST_MAC,
        tag_mac = super::folders::TAG_MAC,
    )
}

pub fn meta_data(instance_id: &str) -> String {
    format!("instance-id: {instance_id}\nlocal-hostname: willyagent\n")
}

pub fn user_data(host: &Host) -> String {
    let (layout, variant) = &host.keyboard;
    let locale = &host.locale;
    let timezone = host.timezone.as_deref().map(|tz| format!("timezone: {tz}\n")).unwrap_or_default();
    format!(
        r#"#cloud-config
hostname: willyagent
{timezone}locale: {locale}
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
{guest_packages}runcmd:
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
        guest_packages = GUEST_PACKAGES.iter().map(|p| format!("  - {p}\n")).collect::<String>(),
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
        let host = Host { keyboard: ("fr".into(), "mac".into()), locale: "fr_FR.UTF-8".into(), timezone: Some("Europe/Paris".into()) };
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
    fn mac_locales_become_glibc_locales() {
        assert_eq!(locale("fr_FR"), "fr_FR.UTF-8");
        assert_eq!(locale("fr_CH@rg=chzzzz"), "fr_CH.UTF-8");
        assert_eq!(locale("de"), "de_DE.UTF-8");
        assert_eq!(locale("en"), "en_US.UTF-8");
        assert_eq!(locale(""), "en_US.UTF-8");
    }

    #[test]
    fn boot_script_waits_for_the_desktop_session() {
        let host = Host { keyboard: ("fr".into(), "mac".into()), locale: "fr_FR.UTF-8".into(), timezone: None };
        let b = boot_script(&host);
        // La langue du Mac, générée si elle manque, puis la session rouverte.
        assert!(b.contains("grep -qx \"LANG=fr_FR.UTF-8\" /etc/default/locale"));
        assert!(b.contains("locale-gen && update-locale LANG=fr_FR.UTF-8 && relogin=1"));
        assert!(b.contains("mountpoint -q /home/willy/memoire || mount -t virtiofs memoire /home/willy/memoire"));
        assert!(b.contains("mountpoint -q /home/willy/Mac || mount -t virtiofs mac /home/willy/Mac"));
        // Le proxy de l'app pour tout, apt compris ; la session rouverte s'il vient d'être posé.
        assert!(b.contains("echo \"$v=http://127.0.0.1:3128\" >> /etc/environment"));
        assert!(b.contains("Acquire::https::Proxy \"http://127.0.0.1:3128\""));
        assert!(b.contains("[ -n \"$relogin\" ] && systemctl restart lightdm.service"));
        // Installés avant le proxy : willy-guest, qui le sert, n'a pas encore démarré.
        assert!(b.find("apt-get install").unwrap() < b.find("_proxy=").unwrap());
        // willy-guest : ses paquets (installés s'il en manque), son service sous willy.
        assert!(b.contains(&format!("dpkg -s {}", GUEST_PACKAGES.join(" "))));
        assert!(b.contains(&format!("ExecStart=/usr/bin/python3 {GUEST_SYSTEM}/{GUEST_SCRIPT}")));
        assert!(b.contains("User=willy") && b.contains("systemctl restart willy-guest.service"));
        // Une machine neuve les reçoit dès son installation.
        let u = user_data(&Host { keyboard: ("us".into(), String::new()), locale: "en_US.UTF-8".into(), timezone: None });
        assert!(GUEST_PACKAGES.iter().all(|p| u.contains(&format!("  - {p}\n"))));
        assert!(b.contains("pgrep -u willy -x xfce4-session"));
        assert!(b.contains(&format!("> {GUEST_SYSTEM}/{STATE_BOOTED}")));
    }

    #[test]
    fn iso_is_built_with_hdiutil() {
        let dir = std::env::temp_dir().join(format!("willyagent-seed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = Host { keyboard: ("us".into(), "".into()), locale: "en_US.UTF-8".into(), timezone: None };
        let iso = build_iso(&dir, &host, "essai").unwrap();
        let bytes = std::fs::read(&iso).unwrap();
        // Descripteur de volume ISO 9660 au secteur 16, avec le nom du volume.
        assert_eq!(&bytes[32769..32774], b"CD001");
        assert!(bytes[32808..32840].starts_with(b"CIDATA") || bytes[32808..32840].starts_with(b"cidata"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
