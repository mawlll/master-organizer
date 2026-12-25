// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Negozi finti in una cartella temporanea: registro e indirizzi finti, niente del computer vero.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::registro::{Dato, Finto, Ramo, Registro};
use super::*;
use crate::ambiente::Sistema;
use crate::prova::Prova;

/// Una copia di Windows finta: `Programmi`, `ProgramData`, `AppData` nella cartella di prova.
fn windows(p: &Prova) -> Arc<Finto> {
    p.sistema(Sistema::Windows);
    p.casa(&p.d.join("casa"));
    p.ambiente("ProgramData", Some(&p.d.join("pd").display().to_string()));
    p.ambiente("ProgramFiles(x86)", Some(&p.d.join("pf86").display().to_string()));
    p.ambiente("APPDATA", Some(&p.d.join("appdata").display().to_string()));
    p.innesta("spazio.unita", Vec::<crate::spazio::disco::Unita>::new());
    let reg = Arc::new(Finto::default());
    let come_registro: Arc<dyn Registro> = reg.clone();
    p.innesta("giochi.registro", come_registro);
    reg
}

/// Il percorso come lo scrivono i file di Steam e i JSON (barre rovesciate doppie).
fn doppio(p: &Path) -> String {
    p.display().to_string().replace('\\', "\\\\")
}

fn manifesto(p: &Prova, libreria: &str, id: u32, nome: &str, cartella: &str, bit: u32, altro: &str) {
    p.file(
        &format!("{libreria}/steamapps/appmanifest_{id}.acf"),
        &format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{nome}\"\n\t\"StateFlags\"\t\t\"{bit}\"\n\t\"installdir\"\t\t\"{cartella}\"\n{altro}\n}}\n"),
    );
}

fn di<'a>(v: &'a Trovati, nome: &str) -> &'a Gioco {
    v.giochi.iter().find(|g| g.nome == nome).unwrap_or_else(|| panic!("{nome} manca: {v:#?}"))
}

fn nomi(v: &Trovati) -> Vec<&str> {
    v.giochi.iter().map(|g| g.nome.as_str()).collect()
}

/// Gli indirizzi aperti finiscono qui.
fn aperti(p: &Prova) -> Arc<Mutex<Vec<PathBuf>>> {
    let lista = Arc::new(Mutex::new(Vec::new()));
    let l = lista.clone();
    let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
        l.lock().unwrap().push(x.to_path_buf());
        Ok(())
    });
    p.innesta("processo.apri", finto);
    lista
}

#[test]
fn steam_librerie_stati_e_tempi() {
    let p = Prova::nuova();
    let reg = windows(&p);
    // il percorso di Steam nel registro ha la barra dritta
    let steam = p.d.join("Steam").display().to_string().replace('\\', "/");
    reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &steam)]);
    reg.testi(Ramo::Macchina, r"SOFTWARE\WOW6432Node\Valve\Steam", &[("InstallPath", &p.d.join("Steam").display().to_string())]);
    let (due, via) = (p.d.join("Due"), p.d.join("staccata"));
    p.file(
        "Steam/steamapps/libraryfolders.vdf",
        &format!(
            "\"libraryfolders\"\n{{\n\"contentstatsid\" \"-5\"\n\"0\" {{ \"path\" \"{}\" }}\n\"1\" {{ \"path\" \"{}\" \"apps\" {{ \"730\" \"5\" }} }}\n\"2\" \"{}\"\n}}",
            doppio(&p.d.join("Steam")),
            doppio(&due),
            doppio(&via)
        ),
    );
    manifesto(&p, "Steam", 730, "Counter-Strike 2", "CS2", 4, "\"SizeOnDisk\" \"5000\" \"LastPlayed\" \"1700000000\" \"LastUpdated\" \"1700000100\"");
    p.file("Steam/steamapps/common/CS2/game/cs2.exe", "x");
    manifesto(&p, "Steam", 10, "In arrivo", "Arrivo", 1026, "");
    manifesto(&p, "Steam", 11, "Sparito", "Sparito", 4, "\"LastPlayed\" \"1600000000\"");
    manifesto(&p, "Steam", 228_980, "Steamworks Common Redistributables", "Steamworks Shared", 4, "");
    manifesto(&p, "Steam", 12, "Fuori", "..", 4, "");
    manifesto(&p, "Steam", 13, "Fuori due", "a/../../b", 4, "");
    p.file("Steam/steamapps/appmanifest_14.acf", "robaccia");
    p.file("Steam/steamapps/appmanifest_vecchio.acf.tmp", "non e' un manifesto");
    manifesto(&p, "Due", 20, "Da aggiornare", "Agg", 6, "");
    p.file("Due/steamapps/common/Agg/a.bin", "123456");
    manifesto(&p, "Due", 21, "Proton 9.0", "Proton 9.0", 4, "");
    p.file(
        "Steam/userdata/123/config/localconfig.vdf",
        "\"UserLocalConfigStore\" { \"friends\" { \"PersonaName\" \"segreto\" } \"Software\" { \"Valve\" { \"steam\" { \"apps\" { \"730\" { \"LastPlayed\" \"1650000000\" \"Playtime\" \"90\" } } } } } }",
    );
    p.file(
        "Steam/userdata/456/config/localconfig.vdf",
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"730\" { \"LastPlayed\" \"1660000000\" \"Playtime\" \"30\" } \"20\" { \"LastPlayed\" \"86400\" \"Playtime\" \"5\" } } } } } }",
    );
    let mut v = trova();
    assert_eq!(nomi(&v), ["Counter-Strike 2", "Da aggiornare", "In arrivo", "Sparito"]);
    assert_eq!(v.scollegate, std::slice::from_ref(&via));
    let rotti: Vec<String> = v.non_letti.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(rotti, ["appmanifest_12.acf", "appmanifest_13.acf", "appmanifest_14.acf"], "chi porta fuori dalla libreria non si guarda");
    let cs = di(&v, "Counter-Strike 2").clone();
    assert_eq!((cs.byte, cs.ultima, cs.minuti, cs.stato), (Some(5000), Some(1_660_000_000), Some(120), Stato::Pronto));
    assert_eq!(cs.cartella, pulito(&p.d.join("Steam/steamapps/common/CS2")));
    assert_eq!(cs.avvia.as_deref(), Some("steam://rungameid/730"));
    assert_eq!(di(&v, "In arrivo").stato, Stato::InScarico);
    let sparito = di(&v, "Sparito");
    assert_eq!((sparito.stato, sparito.ultima), (Stato::Manca, Some(1_600_000_000)));
    assert_eq!(di(&v, "Da aggiornare").stato, Stato::DaAggiornare);
    assert_eq!((di(&v, "Da aggiornare").ultima, di(&v, "Da aggiornare").minuti), (None, Some(5)), "86400 = Steam non lo sa");
    assert!(!format!("{v:?}").contains("segreto"));
    for g in &mut v.giochi {
        completa(g, &Ferma::nuovo());
    }
    assert_eq!(di(&v, "Counter-Strike 2").anticheat, ["VAC"]);
    assert_eq!(di(&v, "Da aggiornare").byte, Some(6), "Steam non lo dice: si conta");
    assert_eq!(di(&v, "Sparito").byte, None);
}

#[test]
fn steam_data_del_manifesto_solo_se_dice_qualcosa() {
    let p = Prova::nuova();
    windows(&p);
    // senza registro: la cartella di solito
    manifesto(&p, "pf86/Steam", 1, "Appena messo", "A", 4, "\"LastPlayed\" \"1700000000\" \"LastUpdated\" \"1700000100\"");
    manifesto(&p, "pf86/Steam", 2, "Giocato", "B", 4, "\"LastPlayed\" \"1700009000\" \"LastUpdated\" \"1700000100\"");
    let v = trova();
    assert_eq!((di(&v, "Appena messo").ultima, di(&v, "Giocato").ultima), (None, Some(1_700_009_000)));
    assert!(v.non_letti.is_empty() && v.scollegate.is_empty());
    // un elenco delle librerie rotto si dice, e i giochi della cartella di Steam ci sono lo stesso
    p.file("pf86/Steam/steamapps/libraryfolders.vdf", "\"altro\" { }");
    let v = trova();
    assert_eq!((v.giochi.len(), v.non_letti.len()), (2, 1));
}

#[test]
fn steam_su_linux_e_flatpak() {
    let p = Prova::nuova();
    p.sistema(Sistema::Linux);
    p.casa(&p.d);
    manifesto(&p, ".local/share/Steam", 1, "Nativo", "N", 4, "");
    manifesto(&p, ".var/app/com.valvesoftware.Steam/.local/share/Steam", 2, "Flatpak", "F", 4, "");
    p.file(".local/share/Steam/steamapps/common/N/x", "1");
    // Proton appena scaricato, con un nome che non dice niente
    manifesto(&p, ".local/share/Steam", 3, "Strumento", "S", 4, "");
    p.file(".local/share/Steam/steamapps/common/S/toolmanifest.vdf", "");
    let v = trova();
    assert_eq!(nomi(&v), ["Flatpak", "Nativo"]);
    assert_eq!(di(&v, "Flatpak").stato, Stato::Manca);
}

#[test]
fn epic_e_heroic() {
    let p = Prova::nuova();
    windows(&p);
    let dove = |n: &str| doppio(&p.d.join(n));
    let item = |n: &str, corpo: String| p.file(&format!("pd/Epic/EpicGamesLauncher/Data/Manifests/{n}.item"), &corpo);
    p.file("giochi/Uno/a", "1");
    item("1", format!("\u{feff}{{\"DisplayName\":\"Uno\",\"InstallLocation\":\"{}\",\"AppName\":\"Fox\",\"CatalogNamespace\":\"ns\",\"CatalogItemId\":\"it\",\"InstallSize\":77,\"AppCategories\":[\"public\",\"games\"]}}", dove("giochi/Uno")));
    item("2", format!("{{\"DisplayName\":\"Aggiunta\",\"InstallLocation\":\"{}\",\"AppName\":\"X\",\"AppCategories\":[\"addons\"]}}", dove("giochi/Uno")));
    item("3", format!("{{\"DisplayName\":\"A meta'\",\"InstallLocation\":\"{}\",\"AppName\":\"Y z\",\"bIsIncompleteInstall\":true}}", dove("giochi/Due")));
    item("4", "{ rotto".into());
    item("5", format!("{{\"DisplayName\":\"Motore\",\"InstallLocation\":\"{}\",\"AppName\":\"UE\",\"AppCategories\":[\"plugins/engine\"]}}", dove("giochi/UE")));
    p.file(
        "appdata/heroic/legendaryConfig/legendary/installed.json",
        &format!("{{\"Abc\":{{\"title\":\"Da Heroic\",\"install_path\":\"{}\",\"install_size\":9}},\"Dlc\":{{\"title\":\"D\",\"is_dlc\":true,\"install_path\":\"{0}\"}}}}", dove("giochi/H")),
    );
    p.file("appdata/heroic/gog_store/installed.json", &format!("{{\"installed\":[{{\"appName\":\"99\",\"install_path\":\"{}\",\"install_size\":\"1 GiB\",\"is_dlc\":false}}]}}", dove("giochi/G")));
    p.file("appdata/heroic/store_cache/gog_library.json", "{\"games\":[{\"app_name\":\"99\",\"title\":\"Un GOG\"}]}");
    p.file("appdata/heroic/sideload_apps/library.json", &format!("{{\"games\":[{{\"app_name\":\"m1\",\"title\":\"A mano\",\"install\":{{\"executable\":\"{}\"}}}}]}}", dove("giochi/M/gioco.exe")));
    p.file("appdata/heroic/store/timestamp.json", "{\"Abc\":{\"lastPlayed\":\"2026-12-01T10:00:00.000Z\",\"totalPlayed\":61.5}}");
    let v = trova();
    assert_eq!(nomi(&v), ["A mano", "A meta'", "Da Heroic", "Un GOG", "Uno"]);
    assert_eq!(v.non_letti.len(), 1);
    let uno = di(&v, "Uno");
    assert_eq!((uno.byte, uno.stato), (Some(77), Stato::Pronto));
    assert_eq!(uno.avvia.as_deref(), Some("com.epicgames.launcher://apps/ns%3Ait%3AFox?action=launch&silent=true"));
    let meta = di(&v, "A meta'");
    assert_eq!((meta.stato, &meta.avvia), (Stato::InScarico, &None), "un codice con uno spazio non finisce in un indirizzo");
    let h = di(&v, "Da Heroic");
    assert_eq!((h.byte, h.minuti, h.ultima), (Some(9), Some(61), Some(1_796_119_200)));
    assert_eq!(h.avvia.as_deref(), Some("heroic://launch?appName=Abc&runner=legendary"));
    let mut a_mano = di(&v, "A mano").clone();
    assert_eq!((di(&v, "Un GOG").byte, &a_mano.cartella), (None, &pulito(&p.d.join("giochi/M"))));
    p.file("giochi/M/EasyAntiCheat/altro.sys", "di un altro gioco");
    completa(&mut a_mano, &Ferma::nuovo());
    assert!(a_mano.anticheat.is_empty(), "i file della cartella possono essere di altri: {:?}", a_mano.anticheat);
    assert_eq!((a_mano.mista, a_mano.byte), (true, None), "la cartella puo' essere Download: il suo peso non e' quello del gioco");
    assert!(v.giochi.iter().all(|g| g.mista == (g.nome == "A mano")));
}

#[test]
fn negozi_del_registro_e_xbox() {
    let p = Prova::nuova();
    let reg = windows(&p);
    let dove = |n: &str| p.d.join(n).display().to_string();
    for c in ["GOG", "Ubi", "SC", "EA", "Lol", "GTA"] {
        p.file(&format!("g/{c}/a.exe"), "12");
    }
    let base = r"SOFTWARE\WOW6432Node\GOG.com\Games";
    reg.testi(Ramo::Macchina, &format!(r"{base}\100"), &[("gameName", "Di GOG"), ("path", &dove("g/GOG")), ("exe", &dove("g/GOG/a.exe")), ("launchParam", "-x")]);
    reg.testi(Ramo::Macchina, &format!(r"{base}\101"), &[("gameName", "Aggiunta"), ("path", &dove("g/GOG")), ("dependsOn", "100")]);
    let dis = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    reg.testi(Ramo::Macchina, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\55", &[("InstallDir", &dove("g/Ubi").replace('\\', "/"))]);
    reg.testi(Ramo::Macchina, &format!(r"{dis}\Uplay Install 55"), &[("DisplayName", "Di Ubisoft")]);
    let toglie = p.file("pd/Battle.net/Agent/Blizzard Uninstaller.exe", "MZ");
    let battle = &*format!("\"{}\" --uid=s1 --x", toglie.display());
    reg.testi(Ramo::Macchina, &format!(r"{dis}\StarCraft"), &[("DisplayName", "StarCraft"), ("InstallLocation", &dove("g/SC")), ("UninstallString", battle)]);
    reg.testi(Ramo::Macchina, &format!(r"{dis}\Resto"), &[("DisplayName", "Resto"), ("InstallLocation", &dove("g/non c'e'")), ("UninstallString", battle)]);
    reg.testi(Ramo::Macchina, &format!(r"{dis}\BN"), &[("DisplayName", "Battle.net"), ("InstallLocation", &dove("g/SC")), ("UninstallString", battle)]);
    reg.testi(
        Ramo::Macchina,
        &format!(r"{dis}\{{EA}}"),
        &[("DisplayName", "Di EA"), ("InstallLocation", &dove("g/EA")), ("UninstallString", "\"C:\\X\\EAInstaller\\Y\\Cleanup.exe\" uninstall_game")],
    );
    reg.testi(Ramo::Utente, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\7zip", &[("DisplayName", "7-Zip"), ("InstallLocation", &dove("g/EA")), ("UninstallString", "x")]);
    let rockstar = pulito(&p.file("Rockstar Games/Launcher/Launcher.exe", "MZ"));
    let via = pulito(&p.file("Rockstar Games/Launcher/uninstall.exe", "MZ"));
    let comando = format!("\"{}\" -enableFullMode -uninstall=gta5", via.display());
    reg.testi(Ramo::Macchina, &format!(r"{dis}\GTA"), &[("DisplayName", "GTA"), ("InstallLocation", &dove("g/GTA")), ("UninstallString", &comando)]);
    p.file("g/EA/__Installer/installerdata.xml", "<DiPManifest><contentIDs>\n<contentID> 71067 </contentID><contentID>2</contentID></contentIDs></DiPManifest>");
    let riot = pulito(&p.file("Riot Client/RiotClientServices.exe", "MZ"));
    reg.testi(
        Ramo::Utente,
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Riot Game league_of_legends.live",
        &[("UninstallString", &format!("\"{}\" --uninstall-product=league_of_legends --uninstall-patchline=live", riot.display()))],
    );
    p.file(
        "pd/Battle.net/Agent/aggregate.json",
        "{\"installed\":[{\"product_id\":\"s1\",\"name\":\"StarCraft\",\"launch_uri\":\"battlenet://S1\",\"last_played_timestamp\":1700000000123}]}",
    );
    p.file(
        "pd/Riot Games/Metadata/league_of_legends.live/league_of_legends.live.product_settings.yaml",
        &format!("product_install_full_path: \"{}\"\nshortcut_name: \"League of Legends.lnk\"\n", dove("g/Lol").replace('\\', "/")),
    );
    p.file("pd/Riot Games/Metadata/riot_client.live/riot_client.live.product_settings.yaml", &format!("product_install_full_path: \"{}\"", dove("g/Lol")));
    // Xbox: un gioco e un contenuto aggiuntivo
    let mut radice = b"RGBX\x01\0\0\0".to_vec();
    radice.extend("Giochi Xbox\0..\0Miei\\Xbox\0Miei\\..\\..\0".encode_utf16().flat_map(u16::to_le_bytes));
    p.file_byte("disco/.GamingRoot", &radice);
    p.file(
        "disco/Giochi Xbox/Forza/Content/MicrosoftGame.config",
        "<Game><Identity Name=\"Studio.Forza\" Publisher=\"CN=1\"/><ExecutableList><Executable Name=\"f.exe\" Id=\"Forza\"/></ExecutableList><ShellVisuals DefaultDisplayName=\"ms-resource:x\"/></Game>",
    );
    p.file(
        "disco/Miei/Xbox/Halo/Content/MicrosoftGame.config",
        "<Game><Identity Name=\"Studio.Halo\"/><ExecutableList><Executable Name=\"h.exe\"/></ExecutableList><ShellVisuals DefaultDisplayName=\"Halo\"/></Game>",
    );
    p.file("disco/Giochi Xbox/Forza DLC/Content/MicrosoftGame.config", "<Game><Identity Name=\"Studio.Dlc\"/></Game>");
    reg.testi(
        Ramo::Utente,
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages\Studio.Forza_1.0.0.0_x64__8abc",
        &[("DisplayName", "x")],
    );
    p.innesta("spazio.unita", vec![crate::spazio::disco::Unita { percorso: p.d.join("disco"), totale: 1, libero: 1 }]);
    // lo stesso gioco di GOG aggiunto anche a mano in Heroic: resta di GOG, con quello che sa Heroic
    p.file(
        "appdata/heroic/sideload_apps/library.json",
        &format!("{{\"games\":[{{\"app_name\":\"m1\",\"title\":\"A mano\",\"install\":{{\"executable\":\"{}\"}}}}]}}", doppio(&p.d.join("g/GOG/a.exe"))),
    );
    p.file("appdata/heroic/store/timestamp.json", "{\"m1\":{\"lastPlayed\":\"2026-12-01T10:00:00.000Z\",\"totalPlayed\":61.5}}");
    let v = trova();
    assert_eq!(nomi(&v), ["Di EA", "Di GOG", "Di Ubisoft", "Forza", "GTA", "Halo", "League of Legends", "StarCraft"]);
    assert_eq!(v.non_letti, [p.d.join("disco/.GamingRoot").components().collect::<std::path::PathBuf>()], "una cartella che porta fuori si dice");
    assert!(v.giochi.iter().all(|g| g.stato == Stato::NonSiSa), "questi negozi non dicono se stanno scaricando");
    let gog = di(&v, "Di GOG");
    assert_eq!((gog.negozio, gog.mista, gog.minuti, gog.ultima), (Negozio::Gog, false, Some(61), Some(1_796_119_200)));
    // senza Galaxy parte da solo; con Galaxy lo fa partire lui
    let visti = aperti(&p);
    let ultimo = || visti.lock().unwrap().pop().unwrap().display().to_string();
    lancia(gog.lancio.as_ref().unwrap()).unwrap();
    assert_eq!(ultimo(), format!("{} -x", p.d.join("g").join("GOG").join("a.exe").display()));
    assert!(gog.disinstallatore.is_none());
    p.file("g/GOG/unins000.exe", "MZ");
    let galaxy = pulito(&p.file("Galaxy/GalaxyClient.exe", "MZ"));
    reg.testi(Ramo::Macchina, r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths", &[("client", &dove("Galaxy"))]);
    let dopo = trova();
    let gog = di(&dopo, "Di GOG");
    lancia(gog.lancio.as_ref().unwrap()).unwrap();
    let cartella = p.d.join("g").join("GOG");
    assert_eq!(ultimo(), format!("{} /launchViaAutostart /gameId=100 /command=runGame /path=\"{}\"", galaxy.display(), cartella.display()));
    disinstalla(gog.disinstallatore.as_ref().unwrap(), &Ferma::nuovo()).unwrap();
    assert_eq!(ultimo(), cartella.join("unins000.exe").display().to_string());
    // Rockstar, EA, Riot
    let gta = di(&v, "GTA");
    lancia(gta.lancio.as_ref().unwrap()).unwrap();
    assert_eq!(ultimo(), format!("{} -launchTitleInFolder \"{}\"", rockstar.display(), p.d.join("g").join("GTA").display()));
    disinstalla(gta.disinstallatore.as_ref().unwrap(), &Ferma::nuovo()).unwrap();
    assert_eq!(ultimo(), format!("{} -enableFullMode -uninstall=gta5", via.display()));
    assert_eq!(di(&v, "Di EA").avvia.as_deref(), Some("origin2://game/launch?offerIds=71067"));
    let lol = di(&v, "League of Legends");
    lancia(lol.lancio.as_ref().unwrap()).unwrap();
    assert_eq!(ultimo(), format!("{} --launch-product=league_of_legends --launch-patchline=live", riot.display()));
    disinstalla(lol.disinstallatore.as_ref().unwrap(), &Ferma::nuovo()).unwrap();
    assert_eq!(ultimo(), format!("{} --uninstall-product=league_of_legends --uninstall-patchline=live", riot.display()));
    assert_eq!(di(&v, "Forza").togli.as_deref(), Some("ms-settings:appsfeatures-app?Studio.Forza_8abc"));
    assert_eq!(di(&v, "Halo").togli.as_deref(), Some(PROGRAMMI_DI_WINDOWS));
    assert!(v.giochi.iter().filter_map(|g| g.togli.as_ref()).filter(|u| u.starts_with("ms-settings")).all(|u| si_apre(u)));
    let sc = di(&v, "StarCraft");
    assert_eq!((sc.avvia.as_deref(), sc.ultima), (Some("battlenet://lancia/S1"), Some(1_700_000_000)));
    disinstalla(sc.disinstallatore.as_ref().unwrap(), &Ferma::nuovo()).unwrap();
    assert_eq!(*visti.lock().unwrap(), [std::path::PathBuf::from(format!("{} --uid=s1 --x", toglie.display()))]);
    assert!(di(&v, "Di EA").disinstallatore.is_none(), "il file non c'e': resta l'elenco di Windows");
    for altro in ["C:\\x\\Launcher.exe -uninstall=a".into(), format!("\"{}\"", toglie.display()), format!("\"{}\" /x", p.file("pd/altro.exe", "MZ").display())] {
        assert!(Comando::da(&altro).is_none(), "{altro}");
    }
    assert_eq!(di(&v, "Di Ubisoft").avvia.as_deref(), Some("uplay://launch/55/0"));
    assert_eq!(di(&v, "Forza").avvia.as_deref(), Some(r"shell:AppsFolder\Studio.Forza_8abc!Forza"));
    let mut lol = di(&v, "League of Legends").clone();
    assert_eq!((lol.negozio, &lol.avvia), (Negozio::Riot, &None));
    completa(&mut lol, &Ferma::nuovo());
    assert_eq!((lol.anticheat, lol.byte), (vec!["Vanguard".to_string()], Some(2)));
    // fermato: nessun numero a meta'
    let (mut g, ferma) = (di(&v, "Di GOG").clone(), Ferma::nuovo());
    ferma.ferma();
    completa(&mut g, &ferma);
    assert_eq!(g.byte, None);
}

#[test]
fn lo_stesso_gioco_in_due_negozi_si_conta_una_volta() {
    let p = Prova::nuova();
    let reg = windows(&p);
    manifesto(&p, "pf86/Steam", 1, "Di Ubisoft su Steam", "Ubi", 4, "\"SizeOnDisk\" \"8\"");
    let cartella = p.file("pf86/Steam/steamapps/common/Ubi/a", "1").parent().unwrap().display().to_string();
    reg.testi(Ramo::Macchina, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\9", &[("InstallDir", &cartella)]);
    let v = trova();
    assert_eq!(v.giochi.len(), 1);
    assert_eq!((v.giochi[0].negozio, v.giochi[0].byte), (Negozio::Steam, Some(8)));
}

/// Counter-Strike e Half-Life stanno davvero nella stessa cartella.
#[test]
fn due_giochi_dello_stesso_negozio_nella_stessa_cartella_restano_due() {
    let p = Prova::nuova();
    let _reg = windows(&p);
    manifesto(&p, "pf86/Steam", 10, "Counter-Strike", "Half-Life", 4, "\"LastPlayed\" \"1500000000\"");
    manifesto(&p, "pf86/Steam", 70, "Half-Life", "Half-Life", 1026, "\"LastPlayed\" \"1600000000\"");
    p.file("pf86/Steam/steamapps/common/Half-Life/hl.exe", "1");
    let v = trova();
    assert_eq!(nomi(&v), ["Counter-Strike", "Half-Life"]);
    assert_eq!((di(&v, "Counter-Strike").ultima, di(&v, "Counter-Strike").stato), (Some(1_500_000_000), Stato::Pronto));
    assert_eq!(di(&v, "Half-Life").stato, Stato::InScarico);
}

#[test]
fn si_aprono_solo_gli_indirizzi_dei_negozi() {
    let p = Prova::nuova();
    let reg = windows(&p);
    let visti = aperti(&p);
    for brutto in [
        "http://x.it", "file:///C:/x.exe", "C:\\x.exe", "steam://", "steam://run/1\" & calc", "ms-settings:altro", "javascript:1", "shell:startup", "",
        "steam://a/../b", "STEAM://rungameid/1", "steam://run/1\n", "ms-settings:appsfeatures&x",
    ] {
        assert!(apri(brutto, &Ferma::nuovo()).is_err() && !si_apre(brutto), "{brutto}");
    }
    // Steam non registrato: si dice, non si apre una finestra di Windows
    assert!(apri("steam://rungameid/1", &Ferma::nuovo()).unwrap_err().to_string().contains("non risulta installato"));
    assert!(visti.lock().unwrap().is_empty());
    reg.metti(Ramo::Classi, "steam", "URL Protocol", Dato::Testo(String::new()));
    // tolto male: l'indirizzo e' rimasto senza il programma
    let comando = r"steam\shell\open\command";
    for morto in [String::new(), format!("\"{}\" \"%1\"", p.d.join("via.exe").display())] {
        reg.testi(Ramo::Classi, comando, &[("", &morto)]);
        assert!(!si_apre("steam://rungameid/1"), "{morto}");
    }
    reg.testi(Ramo::Classi, comando, &[("", &format!("\"{}\" \"%1\"", p.file("steam.exe", "MZ").display()))]);
    apri("steam://rungameid/1", &Ferma::nuovo()).unwrap();
    apri(PROGRAMMI_DI_WINDOWS, &Ferma::nuovo()).unwrap();
    apri(r"shell:AppsFolder\A.B_c!Game", &Ferma::nuovo()).unwrap();
    assert_eq!(visti.lock().unwrap().len(), 3);
    p.sistema(Sistema::Linux);
    apri("heroic://launch?appName=a&runner=gog", &Ferma::nuovo()).unwrap();
}

/// Col programma di Epic chiuso l'indirizzo si perde: prima si apre lui.
#[test]
fn epic_chiuso_prima_si_apre_lui() {
    let p = Prova::nuova();
    let reg = windows(&p);
    let exe = p.file("Epic/EpicGamesLauncher.exe", "MZ");
    reg.testi(Ramo::Classi, "com.epicgames.launcher", &[("URL Protocol", "")]);
    reg.testi(Ramo::Classi, r"com.epicgames.launcher\shell\open\command", &[("", &format!("\"{}\" %1", exe.display()))]);
    p.innesta("giochi.client", std::time::Duration::from_millis(2));
    let (visti, programmi) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    let (v, l, suoi) = (visti.clone(), programmi.clone(), vec![exe.clone(), p.d.join("Epic").join("EpicWebHelper.exe")]);
    let finto: processo::ApriFinto = Arc::new(move |x: &Path| {
        v.lock().unwrap().push(x.to_path_buf());
        *l.lock().unwrap() = suoi.clone();
        Ok(())
    });
    p.innesta("processo.apri", finto);
    let finti: tempo::ApertiFinti = Arc::new(move || programmi.lock().unwrap().clone());
    p.innesta("giochi.aperti", finti);
    let gioco = "com.epicgames.launcher://apps/Fox?action=launch&silent=true";
    apri(gioco, &Ferma::nuovo()).unwrap();
    assert_eq!(*visti.lock().unwrap(), [PathBuf::from(format!("{} -silent", exe.display())), PathBuf::from(gioco)]);
    // aperto: subito
    visti.lock().unwrap().clear();
    apri(gioco, &Ferma::nuovo()).unwrap();
    assert_eq!(*visti.lock().unwrap(), [PathBuf::from(gioco)]);
}

#[test]
fn senza_niente_non_trova_niente() {
    let p = Prova::nuova();
    windows(&p);
    assert_eq!(trova(), Trovati::default());
    for s in [Sistema::Linux, Sistema::Mac] {
        p.sistema(s);
        assert_eq!(trova(), Trovati::default());
    }
}

/// Sul computer vero, sola lettura e solo a mano: quanti giochi per negozio, senza nomi ne' percorsi.
/// `cargo test -p organizer-core --lib -- giochi::prove::su_questo_computer --ignored --nocapture`
#[test]
#[ignore = "legge i negozi veri di questo computer"]
#[allow(clippy::print_stdout)]
fn su_questo_computer() {
    let vero: Arc<dyn Registro> = Arc::new(registro::Vero);
    ambiente::innesti::metti("giochi.registro", vero);
    let inizio = std::time::Instant::now();
    let mut v = trova();
    println!("trova: {:?}", inizio.elapsed());
    for g in &mut v.giochi {
        completa(g, &Ferma::nuovo());
    }
    println!("completa: {:?}", inizio.elapsed());
    let solo = std::time::Instant::now();
    let gia = v.giochi.iter().filter(|g| !g.mista && comprimi::liberati(&g.cartella, &Ferma::nuovo()).is_some_and(|b| b > 0)).count();
    println!("di cui i file compressi: {:?}, giochi compressi {gia}", solo.elapsed());
    let mut per_negozio = std::collections::BTreeMap::new();
    for g in &v.giochi {
        let c: &mut (usize, usize, usize, usize, usize) = per_negozio.entry(g.negozio).or_default();
        c.0 += 1;
        c.1 += usize::from(g.stato == Stato::Pronto);
        c.2 += usize::from(!g.anticheat.is_empty());
        c.3 += usize::from(g.ultima.is_some());
        c.4 += usize::from(g.avvia.as_deref().is_some_and(si_apre));
    }
    println!("(giochi, pronti, con anti-cheat, con data, si avviano)\n{per_negozio:#?}");
    println!("scollegate {} non letti {}", v.scollegate.len(), v.non_letti.len());
    ambiente::innesti::togli("giochi.registro");
}
