// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)

use std::sync::Arc;

use super::*;
use crate::prova::Prova;

fn pezzo(nome: &str, hardware: &str) -> Dispositivo {
    Dispositivo { nome: nome.into(), hardware: vec![hardware.into()], ..Dispositivo::default() }
}

#[test]
fn parole_per_problemi_e_velocita() {
    let _p = Prova::nuova();
    let mut d = pezzo("x", "");
    assert_eq!((d.perche(), d.velocita()), (None, String::new()));
    d.firma = Firma::NonValida;
    assert!(d.perche().is_some());
    d.problema = 28;
    assert_eq!(d.perche(), Some(t("manca il driver")));
    d.problema = 999;
    assert!(d.perche().unwrap().contains("999"));
    d.pcie = Some(Pcie { ora: (3, 4), massimo: (3, 4) });
    assert_eq!(d.velocita(), "PCIe 3.0 x4");
    d.pcie = Some(Pcie { ora: (3, 8), massimo: (4, 16) });
    assert!(d.velocita().contains("PCIe 3.0 x8") && d.velocita().contains("PCIe 4.0 x16"));
    let lento = Dispositivo { usb: Some(Usb { ora: VelocitaUsb::Alta, puo_di_piu: true }), ..Dispositivo::default() };
    assert!(lento.perche().is_some() && lento.velocita().contains("480"));
}

#[test]
fn prima_i_problemi_poi_i_controller() {
    let p = Prova::nuova();
    let nvme = Dispositivo { controller: Controller::da_classe(1, 8), ..pezzo("nvme", "") };
    p.innesta("dispositivi.elenco", vec![pezzo("a", ""), nvme, Dispositivo { problema: 43, ..pezzo("z", "") }]);
    assert_eq!(elenco().unwrap().iter().map(|d| d.nome.as_str()).collect::<Vec<_>>(), ["z", "nvme", "a"]);
    assert_eq!(Controller::da_classe(0xC, 3), Some(Controller::Usb));
    assert_eq!(Controller::da_classe(3, 0), None);
}

#[test]
fn solo_pagine_ufficiali() {
    let p = Prova::nuova();
    let di = |d: &Dispositivo| pagina_produttore(d).map(|x| x.di);
    // la marca sulla scatola vince sul chip
    assert_eq!(di(&pezzo("TP-Link Wi-Fi 7 PCIe Adapter", "PCI\\VEN_14C3&DEV_7925")).as_deref(), Some("TP-Link"));
    assert_eq!(di(&pezzo("Controller", "PCI\\VEN_10EC&DEV_8168&SUBSYS_1")).as_deref(), Some("Realtek"));
    assert_eq!(di(&pezzo("Mouse", "USB\\VID_046D&PID_C52B")).as_deref(), Some("Logitech"));
    assert_eq!(di(&pezzo("GraphPlus damd", "PCI\\VEN_FFFF&DEV_1")), None);
    assert_eq!(di(&pezzo("x", "PCI\\VEN_è&DEV")), None);
    // assemblato: il computer non ha un nome vero, la scheda madre si'
    p.innesta("dispositivi.computer", ("System manufacturer".to_string(), "ASRock B650".to_string()));
    assert_eq!(pagina_computer().unwrap().di, "ASRock");
    p.innesta("dispositivi.computer", ("Boh".to_string(), String::new()));
    assert_eq!(pagina_computer(), None);
    let c = pagina_catalogo(&pezzo("x", "PCI\\VEN_10EC&DEV_8168&SUBSYS_12345678&REV_15")).unwrap();
    assert_eq!(c.url, "https://www.catalog.update.microsoft.com/Search.aspx?q=PCI%5CVEN_10EC%26DEV_8168");
    assert_eq!(pagina_catalogo(&pezzo("x", "ROOT\\BOH")), None);
    assert!(pagine::MARCHE.iter().chain(pagine::COMPUTER).all(|m| m.url.starts_with("https://")));
}

#[test]
fn driver_nuovi_da_windows_update() {
    let p = Prova::nuova();
    let risposta = |s: &'static str| -> NuoviFinti { Arc::new(move || Ok(s.to_string())) };
    p.innesta(
        "dispositivi.nuovi",
        risposta("\u{feff}[{\"titolo\":\"Realtek - Net - 1.2\",\"data\":\"2026-10-01\",\"hardware\":\"pci\\\\ven_10ec&dev_8168\"}]\r\n"),
    );
    let n = cerca_nuovi().unwrap();
    assert_eq!((n.len(), n[0].data.as_str()), (1, "2026-10-01"));
    assert!(n[0].vale_per(&pezzo("x", "PCI\\VEN_10EC&DEV_8168")) && !n[0].vale_per(&pezzo("x", "PCI\\VEN_10EC&DEV_1")));
    p.innesta("dispositivi.nuovi", risposta("[]"));
    assert!(cerca_nuovi().unwrap().is_empty());
    p.innesta("dispositivi.nuovi", risposta("{rotto"));
    assert!(cerca_nuovi().is_err());
}

#[test]
fn la_copia_dei_driver_non_sovrascrive() {
    let p = Prova::nuova();
    let da = p.d.join("x.inf_amd64_1");
    fs::create_dir_all(da.join("sotto")).unwrap();
    fs::write(da.join("x.inf"), "inf").unwrap();
    fs::write(da.join("sotto").join("x.sys"), "sys!").unwrap();
    let dest = p.d.join("copie");
    fs::create_dir(&dest).unwrap();
    p.innesta("dispositivi.pacchetti", vec![da, p.d.join("manca.inf_1")]);
    let a = copia_driver(&dest, None, None).unwrap();
    assert_eq!((a.pacchetti, a.byte, a.errori.len()), (1, 7, 1));
    assert_eq!(fs::read(a.dove.join("x.inf_amd64_1").join("sotto").join("x.sys")).unwrap(), b"sys!");
    assert!(fs::read_to_string(a.dove.join("LEGGIMI.txt")).unwrap().contains("pnputil /add-driver"));
    let b = copia_driver(&dest, None, None).unwrap();
    assert_ne!(a.dove, b.dove);
    let ferma = Ferma::nuovo();
    ferma.ferma();
    assert!(matches!(copia_driver(&dest, Some(&ferma), None), Err(Errore::Annullato)));
    p.innesta("dispositivi.pacchetti", Vec::<PathBuf>::new());
    assert!(copia_driver(&dest, None, None).is_err());
}

#[test]
fn linux_legge_sys() {
    let p = Prova::nuova();
    let scrivi = |dove: &str, voci: &[(&str, &str)]| {
        let d = p.d.join(dove);
        fs::create_dir_all(&d).unwrap();
        for (n, v) in voci {
            fs::write(d.join(n), format!("{v}\n")).unwrap();
        }
    };
    scrivi(
        "bus/pci/devices/01",
        &[
            ("vendor", "0x144d"),
            ("device", "0xa808"),
            ("class", "0x010802"),
            ("current_link_speed", "8.0 GT/s PCIe"),
            ("current_link_width", "4"),
            ("max_link_speed", "16.0 GT/s PCIe"),
            ("max_link_width", "4"),
        ],
    );
    scrivi("bus/pci/devices/rotto", &[("vendor", "boh")]);
    scrivi("bus/usb/devices/1-1", &[("idVendor", "046d"), ("idProduct", "c52b"), ("product", "Receiver"), ("speed", "12")]);
    let v = linux::elenco(&p.d);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!((v[0].controller, v[0].pcie), (Some(Controller::Nvme), Some(Pcie { ora: (3, 4), massimo: (4, 4) })));
    assert_eq!((v[1].nome.as_str(), v[1].usb.unwrap().ora), ("Receiver", VelocitaUsb::Piena));
    let n = linux::nomi("# nota\n144d  Samsung\n\ta808  SSD 970\n\t\t144d a801  altro\nC 01  Mass storage\n\t06  SATA\n");
    assert_eq!((n.len(), n[&(0x144d, Some(0xa808))].as_str()), (2, "SSD 970"));
}

/// Il computer vero: solo lettura, niente da installare.
#[cfg(windows)]
#[test]
fn windows_vero_risponde() {
    let v = windows::elenco().unwrap();
    assert!(v.len() > 10 && v.iter().all(|d| !d.nome.is_empty() && !d.id.is_empty()));
    assert!(v.iter().any(|d| matches!(&d.firma, Firma::Valida(chi) if chi.contains("Microsoft"))));
}
