// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
use super::*;
use crate::prova::Prova;

fn voce(id: &str, versione: &str, nuova: &str) -> Voce {
    Voce { nome: id.into(), id: id.into(), versione: versione.into(), nuova: nuova.into() }
}

#[test]
fn importante_vecchio_o_niente() {
    let p = Prova::nuova();
    let adesso = secondi(SystemTime::now()).unwrap();
    let date: DateFinte = [
        ("Acme.Vecchio".to_string(), adesso - VECCHIO_DOPO - 3600),
        ("Acme.Fresco".to_string(), adesso - 3600),
        ("Google.Chrome".to_string(), adesso),
    ]
    .into();
    p.innesta("urgenza.date", date);
    let r = valuta(
        "winget",
        &[
            voce("Acme.Vecchio", "1.0", "1.1"),
            voce("Acme.Fresco", "1.0", "1.1"),
            voce("Acme.SenzaData", "1.0", "1.1"),
            voce("Google.Chrome", "150.0.1", "150.0.2"),
            voce("Acme.Salto", "2.9", "3.0"),
        ],
    );
    assert_eq!(r.get("Acme.Vecchio"), Some(&Urgenza::Vecchio));
    assert_eq!(r.get("Acme.Fresco"), None);
    assert_eq!(r.get("Acme.SenzaData"), None);
    assert_eq!(r.get("Google.Chrome"), Some(&Urgenza::Importante));
    assert_eq!(r.get("Acme.Salto"), Some(&Urgenza::Importante));
}

#[test]
fn programmi_esposti_e_versioni() {
    assert!(esposto("winget", "Python.Python.3.12"));
    assert!(!esposto("winget", "Git.GitLFS"));
    assert!(esposto("apt", "openssl:amd64"));
    assert!(!esposto("apt", "gimp"));
    assert!(salto_di_versione("1:2.0-1", "1:3.0-1"));
    assert!(!salto_di_versione("", "3.0"));
    assert!(!salto_di_versione("Unknown", "3.0"));
}

#[test]
fn date_del_registro_e_dei_nomi() {
    assert_eq!(data_registro("19900101"), Some(631_152_000));
    assert_eq!(data_registro("20260301"), Some(1_772_323_200));
    assert_eq!(data_registro("2026-3-1"), None);
    assert_eq!(data_registro("20261301"), None);
    let r = vec![("acme editor (x64)".to_string(), 10), ("acme editor (x64)".to_string(), 20), ("altro".to_string(), 30)];
    assert_eq!(data_per_nome(&r, "Acme Editor (x64)"), Some(20));
    assert_eq!(data_per_nome(&r, "Acme Edi\u{2026}"), Some(20));
    assert_eq!(data_per_nome(&r, "Acme"), None);
    assert_eq!(data_per_nome(&r, "\u{2026}"), None);
}

#[test]
fn sicurezza_di_apt() {
    let testo = "Listing...\nssl/noble-security,noble-updates 3.1 amd64 [upgradable from: 3.0]\n\
                 gimp/noble-updates 2.1 amd64 [upgradable from: 2.0]\n";
    assert_eq!(analizza_sicurezza_apt(testo), ["ssl"]);
}
