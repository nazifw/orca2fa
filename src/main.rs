mod autotype;
mod config;
mod backup;
mod daemon;
mod icons;
mod importers;
mod install;
mod native_host;
mod otpauth;
mod popup;
mod totp;
mod vault;

use std::io::Write;

fn usage() {
    eprintln!(
        "orca2fa — yerel TOTP doğrulayıcı\n\n\
         Hesaplar:\n  \
         orca2fa add <otpauth://...>             URI ile ekle\n  \
         orca2fa add-secret <issuer> <ad> <b32>  Elle ekle\n  \
         orca2fa import <dosya>                  İçe aktar: .txt (otpauth://), Google Authenticator
                                          (otpauth-migration://), Aegis/2FAS JSON, QR görseli (png/jpg)\n  \
         orca2fa list                            Hesaplar ve güncel kodlar\n  \
         orca2fa code <arama>                    Tek kod yazdır (script için)\n  \
         orca2fa remove <arama>                  Sil\n\n\
         Yedek:\n  \
         orca2fa export <dosya.o2fb>             Parola korumalı yedek al\n  \
         orca2fa restore <dosya.o2fb>            Yedekten geri yükle (mevcutlarla birleştirir)\n\n\
         Tarayıcı:\n  \
         orca2fa domain <arama> <alan.adı>...    Hesabı alan adlarına bağla (eklenti yalnızca bunlarda doldurur)\n  \
         orca2fa install-extension-host          Chrome/Edge native messaging kaydını yap\n\n\
         Güvenlik:\n  \
         orca2fa passphrase set|remove|status    İsteğe bağlı ana parola (kasa parolayla kilitlenir; set --stdin betikler için)\n  \
         orca2fa lock | unlock                   Kasayı hemen kilitle / kilidi aç\n  \
         orca2fa hotkey <ctrl+alt+k>             Genel kısayolu değiştir (varsayılan ctrl+alt+o)\n\n\
         Görünüm:\n  \
         orca2fa theme auto|dark|light           Popup teması (auto = Windows ayarını izler)\n\n\
         Arka plan:\n  \
         orca2fa start                           Tray sürecini arka planda başlat\n  \
         orca2fa popup                           Arama penceresini aç\n  \
         orca2fa daemon                          Tray sürecini bu konsolda çalıştır\n  \
         orca2fa autostart on|off                Windows ile başlat"
    );
}

fn find<'a>(accts: &'a [vault::Account], q: &str) -> Vec<(usize, &'a vault::Account)> {
    let q = q.to_lowercase();
    accts
        .iter()
        .enumerate()
        .filter(|(_, a)| a.issuer.to_lowercase().contains(&q) || a.name.to_lowercase().contains(&q))
        .collect()
}

/// Aynı (issuer, ad, sır) üçlüsü varsa eklemez. Eklenen sayıyı döndürür.
fn merge(into: &mut Vec<vault::Account>, new: Vec<vault::Account>) -> usize {
    let mut added = 0;
    for a in new {
        let dup = into.iter().any(|b| b.secret.eq_ignore_ascii_case(&a.secret) && b.issuer == a.issuer && b.name == a.name);
        if !dup {
            into.push(a);
            added += 1;
        }
    }
    added
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    // Chrome/Edge native messaging ana bilgisayarı olarak başlatıldıysa ilk argüman eklenti kökenidir.
    if cmd.starts_with("chrome-extension://") {
        return native_host::run();
    }
    // Ana parola modunda kasa kilitliyse sor (oturum 15 dk boşta kalana dek açık kalır).
    if matches!(cmd, "add" | "add-secret" | "import" | "import-uris" | "export" | "restore" | "list" | "code" | "remove" | "domain")
        && vault::is_locked()
    {
        let pw = rpassword::prompt_password("Ana parola: ")?;
        vault::unlock(&pw)?;
    }
    match cmd {
        "add" if args.len() == 2 => {
            let a = otpauth::parse(&args[1])?;
            let mut v = vault::load()?;
            println!("Eklendi: {}", a.display());
            v.push(a);
            vault::save(&v)?;
        }
        "add-secret" if args.len() == 4 => {
            totp::decode_secret(&args[3])?;
            let mut v = vault::load()?;
            let a = vault::Account {
                issuer: args[1].clone(),
                name: args[2].clone(),
                secret: args[3].clone(),
                algo: totp::Algo::Sha1,
                digits: 6,
                period: 30,
                title_match: None,
                domains: vec![],
            };
            println!("Eklendi: {}", a.display());
            v.push(a);
            vault::save(&v)?;
        }
        "import" | "import-uris" if args.len() == 2 => {
            let rep = match importers::from_file(&args[1]) {
                Err(e) if importers::needs_password(&e) => {
                    let pw = rpassword::prompt_password(format!("{e}. Yedek parolası: "))?;
                    importers::from_file_pw(&args[1], Some(&pw))?
                }
                other => other?,
            };
            for s in &rep.skipped {
                eprintln!("atlandı: {s}");
            }
            let found = rep.accounts.len();
            let mut v = vault::load()?;
            let added = merge(&mut v, rep.accounts);
            vault::save(&v)?;
            println!("{found} hesap bulundu, {added} yeni eklendi, {} zaten vardı, {} atlandı.", found - added, rep.skipped.len());
        }
        "export" if args.len() == 2 => {
            let v = vault::load()?;
            anyhow::ensure!(!v.is_empty(), "kasa boş");
            let p1 = rpassword::prompt_password("Yedek parolası: ")?;
            anyhow::ensure!(p1.chars().count() >= 8, "parola en az 8 karakter olmalı");
            let p2 = rpassword::prompt_password("Parolayı tekrar girin: ")?;
            anyhow::ensure!(p1 == p2, "parolalar eşleşmiyor");
            std::fs::write(&args[1], backup::encrypt(&v, &p1)?)?;
            println!("{} hesap yedeklendi: {}", v.len(), args[1]);
            println!("Parolayı kaybedersen yedek açılamaz. Dosyayı kasadan ayrı bir yerde sakla.");
        }
        "restore" if args.len() == 2 => {
            let blob = std::fs::read(&args[1])?;
            let pass = rpassword::prompt_password("Yedek parolası: ")?;
            let incoming = backup::decrypt(&blob, &pass)?;
            let mut v = vault::load()?;
            let added = merge(&mut v, incoming);
            vault::save(&v)?;
            println!("{added} hesap geri yüklendi (toplam {}).", v.len());
        }
        "list" => {
            let now = totp::now();
            for a in vault::load()? {
                let c = a.code_at(now)?;
                println!("{} {}  {:>2}s  {}", &c[..c.len() / 2], &c[c.len() / 2..], totp::remaining(now, a.period), a.display());
            }
        }
        "code" if args.len() == 2 => {
            let v = vault::load()?;
            let m = find(&v, &args[1]);
            match m.as_slice() {
                [(_, a)] => {
                    // Yeni satırsız: `| clip` gibi kullanımlara uygun.
                    print!("{}", a.code()?);
                    std::io::stdout().flush()?;
                }
                [] => anyhow::bail!("eşleşme yok: {}", args[1]),
                _ => anyhow::bail!("birden fazla eşleşme, daha belirgin yazın"),
            }
        }
        "remove" if args.len() == 2 => {
            let mut v = vault::load()?;
            let m = find(&v, &args[1]);
            match m.as_slice() {
                [(i, a)] => {
                    println!("Silindi: {}", a.display());
                    let i = *i;
                    v.remove(i);
                    vault::save(&v)?;
                }
                [] => anyhow::bail!("eşleşme yok: {}", args[1]),
                _ => anyhow::bail!("birden fazla eşleşme, daha belirgin yazın"),
            }
        }
        "domain" if args.len() >= 3 => {
            let mut v = vault::load()?;
            let hits: Vec<usize> = find(&v, &args[1]).iter().map(|(i, _)| *i).collect();
            anyhow::ensure!(hits.len() == 1, "{} eşleşme; tam olarak bir hesap seçilmeli", hits.len());
            v[hits[0]].domains = args[2..].iter().map(|d| d.to_lowercase()).collect();
            println!("{} → {}", v[hits[0]].display(), v[hits[0]].domains.join(", "));
            vault::save(&v)?;
        }
        "lock" => {
            vault::lock();
            println!("Kasa kilitlendi.");
        }
        "unlock" => {
            let pw = rpassword::prompt_password("Ana parola: ")?;
            vault::unlock(&pw)?;
            println!("Kilit açıldı (boşta 15 dk sonra yeniden kilitlenir).");
        }
        "passphrase" if args.len() >= 2 => match args[1].as_str() {
            "set" => {
                let (p1, p2) = if args.get(2).map(String::as_str) == Some("--stdin") {
                    // Betikler için: parola stdin'den tek satır (onay istenmez).
                    let mut l = String::new();
                    std::io::stdin().read_line(&mut l)?;
                    let l = l.trim_end_matches(char::is_control).to_string();
                    (l.clone(), l)
                } else {
                    (
                        rpassword::prompt_password("Yeni ana parola (en az 8 karakter): ")?,
                        rpassword::prompt_password("Parolayı tekrar girin: ")?,
                    )
                };
                anyhow::ensure!(p1 == p2, "parolalar eşleşmiyor");
                vault::set_passphrase(&p1)?;
                println!("Ana parola ayarlandı. Parolayı unutursan kasa AÇILAMAZ; `orca2fa export` ile yedek almayı unutma.");
            }
            "remove" => {
                let p = rpassword::prompt_password("Mevcut ana parola: ")?;
                vault::remove_passphrase(&p)?;
                println!("Ana parola kaldırıldı (kasa yine Windows hesabına bağlı).");
            }
            "status" => println!(
                "{}",
                if !vault::passphrase_mode() {
                    "ana parola: kapalı (kasa yalnızca Windows hesabına bağlı)"
                } else if vault::is_locked() {
                    "ana parola: açık — şu an KİLİTLİ"
                } else {
                    "ana parola: açık — oturum açık"
                }
            ),
            _ => usage(),
        },
        "hotkey" if args.len() == 2 => {
            let hk = config::save_hotkey(&args[1])?;
            let was_running = daemon::running();
            if was_running {
                install::stop_running();
                daemon::start_detached()?;
            }
            println!("Kısayol: {}{}", hk.label, if was_running { " (arka plan yeniden başlatıldı)" } else { " (`orca2fa start` ile başlatınca geçerli olur)" });
        }
        "theme" if args.len() == 2 => {
            popup::set_theme_pref(&args[1])?;
            println!("Tema: {}", args[1]);
        }
        "install" => install::install()?,
        "uninstall" => install::uninstall()?,
        "install-extension-host" => native_host::install()?,
        "daemon" => daemon::run()?,
        "start" => {
            daemon::start_detached()?;
            println!("Arka planda başlatıldı (tray ikonu + {}).", config::load_hotkey().label);
        }
        "autostart" if args.len() == 2 && (args[1] == "on" || args[1] == "off") => {
            anyhow::ensure!(daemon::set_autostart(args[1] == "on"), "kayıt defteri güncellenemedi");
            println!("Windows ile başlatma: {}", args[1]);
        }
        "popup" => {
            let target = args.iter().position(|a| a == "--target").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(0);
            popup::run(target)?;
        }
        // Kısayol bunu çalıştırır: tray süreci yoksa başlatır, sonra popup'ı açar.
        "open" => {
            if !daemon::running() {
                daemon::start_detached()?;
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            daemon::spawn_popup(0);
        }
        "clip-clear" => popup::clip_clear()?,
        _ => usage(),
    }
    Ok(())
}
