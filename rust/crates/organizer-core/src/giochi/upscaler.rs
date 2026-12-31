// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! DLSS, FSR e XeSS: cosa un gioco sa gia' usare, e FSR messo dove non c'e' o al posto di DLSS sulle schede che
//! DLSS non ce l'hanno. Lo fa OptiScaler (github.com/optiscaler/OptiScaler, GPL-3.0) con l'FSR 3.1 di AMD
//! (FidelityFX SDK 1.1.4, MIT); nei giochi Unity che non hanno niente anche UnityUpscalerBridge
//! (github.com/cdozdil/UnityUpscalerBridge, GPL-3.0).
//!
//! Provato con una Radeon RX 6600 e un programma che chiede DLSS come un gioco (non con un gioco): in DirectX 12 e
//! 11 l'immagine esce giusta, e se nel gioco c'e' `nvngx_dlss.dll` lui crede di avere una scheda NVIDIA. Coi driver
//! AMD recenti in DirectX 12 e' il driver a dare il suo FSR 4 al posto del 3.1: e' gia' nel computer, non lo si porta.
//!
//! Solo software libero (con l'eccezione di [`anr`], che dice perche'): l'archivio di OptiScaler porta anche librerie chiuse di Intel, AMD e Microsoft, e quelle
//! non si estraggono. Nella cartella del gioco si aggiungono file nuovi e basta: niente di suo si sostituisce, si
//! scrive prima cosa si mette (fra i dati del programma e li' accanto, cosi' si sa anche se il disco cambia
//! lettera), e «togli» leva quello. Con un anti-cheat riconosciuto non si mette.

use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::{Gioco, Negozio, Stato, a_mano, anticheat, chiave, tempo};
use crate::base::{Errore, Esito, Ferma, nome, suffisso_minuscolo};
use crate::rete::{self, Richiesta};
use crate::video::strumento::dallo_zip;
use crate::{ambiente, condiviso, ffmpeg, t, tf};

#[path = "upscaler_anr.rs"]
pub mod anr;

pub const PAGINA: &str = "https://github.com/optiscaler/OptiScaler";
/// I giochi provati dagli autori e da chi lo usa.
pub const PROVATI: &str = "https://github.com/optiscaler/OptiScaler/wiki/Compatibility-List";
pub const PROVATI_UNITY: &str = "https://github.com/cdozdil/UnityUpscalerBridge/blob/master/COMPATIBILITY.md";
/// Ingrandisce da fuori la finestra di un gioco qualunque. Si dice dov'e' e non si installa: il codice e' libero
/// (GPL-3.0-or-later), ma il pacchetto usa un componente di Microsoft senza sorgente e un effetto CC BY-NC.
pub const PAGINA_MAGPIE: &str = "https://github.com/Blinue/Magpie";

const VERSIONE: &str = "0.9.5";
/// La cartella dei file scaricati: da cambiare insieme a una qualunque delle tre [`Fonte`], o chi ha gia' usato la
/// funzione resterebbe coi file vecchi.
const DEPOSITO: &str = "0.9.5-fsr1.1.4-unity0.5.1";
/// Il nome con cui un gioco lo carica: tutti quelli DirectX 11 e 12 chiedono `dxgi.dll`.
pub const ENTRATA: &str = "dxgi.dll";
const INI: &str = "OptiScaler.ini";
const AGGIUNTE: &str = "plugins";
/// Quello che scrivono mentre lavorano.
const RESTI: [&str; 3] = ["OptiScaler.log", "fakenvapi.log", "plugins/UnityUpscalerBridge.log"];
/// Accanto al gioco: cosa si e' messo, uguale alla voce del registro.
const SEGNO: &str = "OptiScaler.organizer.json";
/// Un file che si sta ancora scrivendo.
const A_META: &str = ".organizer";

/// Da mettere nelle opzioni di avvio di Steam su Linux: senza, Proton usa la sua `dxgi.dll`.
pub const RIGA_STEAM: &str = "WINEDLLOVERRIDES=\"dxgi=n,b\" %command%";
/// Un gioco qualunque, disegnato piccolo e ingrandito con FSR 1 (gamescope, per Linux).
pub const RIGA_GAMESCOPE: &str = "gamescope -w 1280 -h 720 -W 1920 -H 1080 -F fsr -f -- %command%";
/// Lo stesso con GE-Proton; quello di Valve non lo sa fare. Mai `PROTON_USE_OPTISCALER` ne' `PROTON_*_UPGRADE`:
/// scaricano da soli le librerie chiuse di NVIDIA, Intel e AMD.
pub const RIGA_GE_PROTON: &str = "WINE_FULLSCREEN_FSR=1 WINE_FULLSCREEN_FSR_MODE=quality %command%";

pub(super) struct Fonte {
    pub(super) url: &'static str,
    pub(super) byte: usize,
    pub(super) impronta: Impronta,
}

pub(super) enum Impronta {
    Sha256(&'static str),
    /// un file dentro un archivio git: il suo nome e' lo SHA-1 di quello che contiene
    Git(&'static str),
}

impl Impronta {
    fn e_di(&self, dati: &[u8]) -> bool {
        match self {
            Impronta::Sha256(x) => sha256(dati) == *x,
            Impronta::Git(x) => esa(Sha1::new().chain_update(format!("blob {}\0", dati.len())).chain_update(dati).finalize()) == *x,
        }
    }
}

const OPTISCALER: Fonte = Fonte {
    url: "https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/Optiscaler_0.9.5-final.20261116.7z",
    byte: 70_418_897,
    impronta: Impronta::Sha256("77e3ed76bed04e1fb32bacb5a72799ff172f3da22ed5231c0cf3e84fe6761662"),
};
const FSR: Fonte = Fonte {
    url: "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/v1.1.4/PrebuiltSignedDLL/amd_fidelityfx_dx12.dll",
    byte: 6_675_664,
    impronta: Impronta::Git("9bd0fbbf687888cceafd8ffb4ec3c91d66939a26"),
};
const UNITY: Fonte = Fonte {
    url: "https://github.com/cdozdil/UnityUpscalerBridge/releases/download/v0.5.1/UnityUpscalerBridge-0.5.1-1f815d0.zip",
    byte: 306_726,
    impronta: Impronta::Sha256("7a7f65b4fbd5748d29ccb85a715761a75c2ba07cf67fb6a227243fe142870fcd"),
};
const FSR_DLL: &str = "amd_fidelityfx_dx12.dll";
const UNITY_FILE: [&str; 2] = ["UnityUpscalerBridge.asi", "UnityUpscalerBridge.ini"];
/// Dall'archivio di OptiScaler: solo quelli liberi (GPL-3.0 e MIT).
const LIBERI: [&str; 4] = ["OptiScaler.dll", INI, "fakenvapi.dll", "fakenvapi.ini"];
/// Tetto di un file estratto.
const TETTO: u64 = 96 * 1024 * 1024;

/// Quanto si scarica la prima volta, in byte.
pub fn da_scaricare(unity: bool) -> u64 {
    let di = |f: &Fonte| f.byte as u64;
    let tolto = |nomi: &[&str], f: &Fonte| if magazzino(nomi).is_some() { 0 } else { di(f) };
    tolto(&LIBERI[..2], &OPTISCALER) + tolto(&[FSR_DLL], &FSR) + if unity { tolto(&UNITY_FILE, &UNITY) } else { 0 }
}

// --- cosa sa gia' fare un gioco ------------------------------------------------------------------------

/// OptiScaler nella cartella del programma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Messo {
    #[default]
    No,
    /// messo da qui: si toglie da qui
    DaQui,
    /// messo da qualcun altro
    DaAltri,
}

/// Cosa si vede dai file. Un FSR chiuso dentro il programma del gioco da fuori non si vede.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sa {
    pub dlss: bool,
    /// i fotogrammi inventati di DLSS
    pub dlss_g: bool,
    pub fsr: bool,
    pub xess: bool,
    /// Unity 2019 o piu' nuovo: anche se non sa fare niente c'e' un'aggiunta che glielo insegna
    pub unity: bool,
    /// il programma vero del gioco: OptiScaler va accanto a lui
    pub programma: Option<PathBuf>,
    pub messo: Messo,
    /// ANR accanto al programma ([`anr`])
    pub anr: Messo,
    /// la cartella del gioco, quando e' tutta sua: l'anti-cheat non si cerca piu' su
    pub sua: Option<PathBuf>,
    /// ... ma di un gioco aggiunto a mano l'abbiamo indovinata dal programma: quella vera puo' stare piu' su
    pub indovinata: bool,
    /// disegna in un modo che OptiScaler non conosce
    pub vecchio: Option<Vecchio>,
}

/// OptiScaler lavora solo con DirectX 11, DirectX 12 e Vulkan, e la sua aggiunta per Unity solo dal 2019 in poi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vecchio {
    /// quale grafica usa, l'unica scritta nel programma
    Grafica(&'static str),
    Unity,
}

impl Vecchio {
    fn perche(self) -> String {
        match self {
            Vecchio::Grafica(quale) => tf("Il gioco usa {0}: OptiScaler funziona solo con DirectX 11, DirectX 12 e Vulkan.", &[&quale]),
            Vecchio::Unity => t("Il gioco è fatto con un Unity più vecchio del 2019: OptiScaler non può fare niente."),
        }
    }
}

const NUOVE: [&str; 4] = ["d3d11", "d3d12", "dxgi", "vulkan-1"];
const VECCHIE: [(&str, &str); 4] = [("d3d9.dll", "DirectX 9"), ("d3d8.dll", "DirectX 8"), ("ddraw.dll", "DirectDraw"), ("opengl32.dll", "OpenGL")];
/// Librerie che nominano ogni grafica senza dire quale usa il gioco.
const DI_TUTTE: [&str; 8] = ["sdl", "libcef", "d3dcompiler", "dxcompiler", "libegl", "libgles", "steam_api", "openvr"];

/// Quali di `cerca` sono nominati in un programma, scritti in un carattere o in due byte; `None` = troppo grande (i
/// giochi vecchi non lo sono) o non si legge.
fn nominati<'a>(p: &Path, cerca: &[&'a str]) -> Option<Vec<&'a str>> {
    if fs::metadata(p).ok()?.len() > 64 << 20 {
        return None;
    }
    let mut dati = fs::read(p).ok()?;
    dati.retain(|b| *b != 0);
    dati.make_ascii_lowercase();
    let mut out: Vec<&str> = Vec::new();
    for i in 0..dati.len() {
        for c in cerca {
            if dati[i] == c.as_bytes()[0] && dati[i..].starts_with(c.as_bytes()) && !out.contains(c) {
                out.push(c);
            }
        }
    }
    Some(out)
}

/// Il gioco usa una grafica troppo vecchia? Solo se si vede bene: nel dubbio `None`.
fn vecchio(programma: &Path, ferma: &Ferma) -> Option<Vecchio> {
    let cartella = programma.parent()?;
    if ferma.richiesto() || a_64_bit(programma) != Some(true) {
        return None;
    }
    let di_unity = cartella.join(format!("{}_Data", a_mano::senza_estensione(programma)));
    if ["globalgamemanagers", "mainData", "data.unity3d"].iter().any(|f| di_unity.join(f).is_file()) {
        // la libreria a parte c'e' dal 2017
        let motore = cartella.join("UnityPlayer.dll");
        let nuovo = motore.exists() && versione(&motore).is_none_or(|v| v >= 2019);
        return (!nuovo).then_some(Vecchio::Unity);
    }
    let tutte: Vec<&str> = VECCHIE.iter().map(|(f, _)| *f).chain(NUOVE).chain(["jvm.dll"]).collect();
    let sue = nominati(programma, &tutte)?;
    // quelli in Java (Project Zomboid) disegnano con LWJGL, cioe' OpenGL: il programma fa solo partire l'archivio
    if sue == ["jvm.dll"] && fs::read_dir(cartella).ok()?.flatten().any(|v| suffisso_minuscolo(&v.path()) == ".jar") {
        return Some(Vecchio::Grafica("OpenGL"));
    }
    let (_, quale) = VECCHIE.iter().find(|(f, _)| sue.contains(f))?;
    if sue.iter().any(|x| NUOVE.contains(x)) {
        return None;
    }
    // il motore puo' stare in una libreria accanto. Quelle messe da OptiScaler non dicono niente del gioco
    let nostre = |n: &str| LIBERI.iter().chain(&[ENTRATA, FSR_DLL]).any(|x| x.eq_ignore_ascii_case(n));
    for v in fs::read_dir(cartella).ok()?.flatten() {
        let n = v.file_name().to_string_lossy().to_lowercase();
        if !n.ends_with(".dll") || nostre(&n) || DI_TUTTE.iter().any(|x| n.starts_with(x)) {
            continue;
        }
        if ferma.richiesto() || nominati(&v.path(), &NUOVE).is_none_or(|x| !x.is_empty()) {
            return None;
        }
    }
    Some(Vecchio::Grafica(quale))
}

impl Sa {
    pub fn qualcosa(&self) -> bool {
        self.dlss || self.fsr || self.xess
    }

    /// I nomi, per la tabella.
    pub fn elenco(&self) -> Vec<&'static str> {
        let voci = [(self.dlss, "DLSS"), (self.dlss_g, "DLSS Frame Generation"), (self.fsr, "FSR"), (self.xess, "XeSS")];
        voci.into_iter().filter_map(|(c, n)| c.then_some(n)).collect()
    }
}

/// L'inizio di un programma o di una libreria per Windows, e dove comincia la sua intestazione.
fn testa(f: &mut fs::File) -> Option<(Vec<u8>, usize)> {
    let mut testa = Vec::new();
    f.take(8192).read_to_end(&mut testa).ok()?;
    if testa.get(..2)? != b"MZ" {
        return None;
    }
    let pe = numero(&testa, 0x3c)? as usize;
    (testa.get(pe..pe.checked_add(4)?)? == b"PE\0\0").then_some((testa, pe))
}

fn numero(dati: &[u8], dove: usize) -> Option<u32> {
    Some(u32::from_le_bytes(dati.get(dove..dove.checked_add(4)?)?.try_into().ok()?))
}

/// Un programma per Windows a 64 bit (vero), a 32 o di altro genere (falso); `None` = non e' un programma.
fn a_64_bit(p: &Path) -> Option<bool> {
    let (testa, pe) = testa(&mut fs::File::open(p).ok()?)?;
    Some(testa.get(pe + 4..pe + 6)? == [0x64, 0x86])
}

/// Il primo numero della versione scritta in una libreria di Windows (`2021` per Unity 2021.3).
fn versione(p: &Path) -> Option<u32> {
    let mut f = fs::File::open(p).ok()?;
    let (testa, pe) = testa(&mut f)?;
    let corto = |d: usize| Some(usize::from(u16::from_le_bytes(testa.get(d..d + 2)?.try_into().ok()?)));
    let prima = pe + 24 + corto(pe + 20)?;
    let sezione = (0..corto(pe + 6)?).map(|n| prima + n * 40).find(|s| testa.get(*s..*s + 8) == Some(b".rsrc\0\0\0"))?;
    let (byte, dove) = (numero(&testa, sezione + 16)?, numero(&testa, sezione + 20)?);
    f.seek(SeekFrom::Start(dove.into())).ok()?;
    let mut risorse = Vec::new();
    f.take(u64::from(byte).min(16 << 20)).read_to_end(&mut risorse).ok()?;
    let firma = 0xFEEF_04BD_u32.to_le_bytes();
    let qui = risorse.windows(4).position(|w| w == firma)?;
    Some(numero(&risorse, qui + 8)? >> 16)
}

/// Come [`guarda`], col programma scelto da chi usa il computer al posto di quello trovato.
pub fn guarda_con(g: &Gioco, programma: &Path, ferma: &Ferma) -> Sa {
    let mut sa = guarda(g, ferma);
    let programma = crate::sicuro::assoluto(programma);
    if let Some(d) = programma.parent() {
        sa.messo = messo_in(d, &carica().unwrap_or_default());
        sa.anr = anr::messo_in(d);
    }
    sa.vecchio = if sa.qualcosa() { None } else { vecchio(&programma, ferma) };
    sa.programma = Some(programma);
    sa
}

/// Cosa sa fare il gioco, guardando la sua cartella. Di una cartella con dentro altro si guarda solo quella del
/// programma.
pub fn guarda(g: &Gioco, ferma: &Ferma) -> Sa {
    let mut sa = Sa::default();
    if g.stato == Stato::Manca {
        return sa;
    }
    sa.sua = (!g.mista).then(|| g.cartella.clone());
    sa.indovinata = g.negozio == Negozio::AMano;
    let messi = carica().unwrap_or_default();
    let radice = match (&g.programma, g.mista) {
        (Some(p), true) => p.parent().unwrap_or(&g.cartella).to_path_buf(),
        _ => g.cartella.clone(),
    };
    let spedito_da_unreal =
        |n: &str| (n.ends_with("-win64-shipping.exe") || n.ends_with("-wingdk-shipping.exe")) && !a_mano::ALTRI.iter().any(|a| n.contains(a));
    let del_motore = |c: &Path| c.strip_prefix(&radice).is_ok_and(|r| r.iter().any(|x| x.eq_ignore_ascii_case("engine")));
    // Unreal, ma col programma vero chiamato in un altro modo: il piu' grosso fra quelli che stanno dove sta lui
    let di_unreal = |c: &Path| {
        let mut su = c.iter().rev().map(|x| x.to_string_lossy().to_lowercase());
        matches!(su.next().as_deref(), Some("win64" | "wingdk")) && su.next().as_deref() == Some("binaries") && !del_motore(c)
    };
    let mut gia_messo = None;
    let mut spedito = None;
    let mut riserva: Option<(u64, PathBuf)> = None;
    for (n, passo) in crate::sicuro::cammina(&radice, false, None).enumerate() {
        if ferma.richiesto() || (g.mista && n > 0) {
            break;
        }
        let nostro = if passo.file.iter().any(|f| f == INI || f == SEGNO) { nostro_in(&passo.cartella, &messi) } else { None };
        // scelto dall'utente l'altra volta: il gioco e' quello, anche se da solo se ne troverebbe un altro
        if let Some(m) = nostro.as_ref().filter(|m| gia_messo.is_none() && !m.programma.is_empty() && passo.file.iter().any(|f| *f == *m.programma)) {
            gia_messo = Some(passo.cartella.join(&m.programma));
        }
        let binari = di_unreal(&passo.cartella);
        for f in &passo.file {
            let n = f.to_string_lossy().to_lowercase();
            // quelli messi da qui non dicono niente del gioco
            if nostro.as_ref().is_some_and(|m| m.file.iter().any(|(x, _)| x.eq_ignore_ascii_case(&n))) {
                continue;
            }
            match n.as_str() {
                "nvngx_dlss.dll" => sa.dlss = true,
                "nvngx_dlssg.dll" => sa.dlss_g = true,
                "libxess.dll" | "libxess_dx11.dll" => sa.xess = true,
                "unityplayer.dll" => sa.unity |= versione(&passo.cartella.join(f)).is_some_and(|v| v >= 2019),
                n if n.ends_with(".dll") && (n.starts_with("amd_fidelityfx_") || n.starts_with("ffx_fsr")) => sa.fsr = true,
                // Unreal: quello in cima alla cartella e' solo un lanciatore
                n if spedito.is_none() && spedito_da_unreal(n) && !del_motore(&passo.cartella) => spedito = Some(passo.cartella.join(f)),
                n if binari && n.ends_with(".exe") && !a_mano::ALTRI.iter().any(|a| n.contains(a)) => {
                    let p = passo.cartella.join(f);
                    let peso = fs::metadata(&p).map_or(0, |m| m.len());
                    if riserva.as_ref().is_none_or(|(x, _)| peso > *x) && a_64_bit(&p) == Some(true) {
                        riserva = Some((peso, p));
                    }
                }
                _ => {}
            }
        }
    }
    sa.programma = gia_messo.or(spedito).or(riserva.map(|(_, p)| p)).or_else(|| programma_vero(g, ferma));
    if let Some(d) = sa.programma.as_deref().and_then(Path::parent) {
        sa.messo = messo_in(d, &messi);
        sa.anr = anr::messo_in(d);
    }
    if !sa.qualcosa() {
        sa.vecchio = sa.programma.as_deref().and_then(|p| vecchio(p, ferma));
    }
    sa
}

/// Il programma del gioco, quando non e' uno di Unreal. Il negozio spesso dice un lanciatore a 32 bit, e il gioco e'
/// un altro: accanto a lui (Diablo II Resurrected) o piu' sotto, in una cartella per i 64 bit (Final Fantasy IX).
fn programma_vero(g: &Gioco, ferma: &Ferma) -> Option<PathBuf> {
    let gioco = anticheat::chiave(&g.nome);
    // le librerie hanno la stessa intestazione dei programmi
    let programma = |p: &Path| suffisso_minuscolo(p) == ".exe" && a_64_bit(p).is_some();
    let di_contorno = |p: &Path| {
        let n = nome(p).to_lowercase();
        tempo::accompagna(p, &gioco) || ["browser", "editor", "error", "switcher"].iter().any(|x| n.contains(x) && !gioco.contains(x))
    };
    let cerca = |quali: &dyn Fn(&Path) -> bool| if g.mista { None } else { a_mano::programma_di(&g.cartella, quali, ferma) };
    let del_negozio = g.programma.clone().filter(|p| p.exists());
    let buono = |p: &Path| programma(p) && !di_contorno(p);
    let della_cartella = anticheat::chiave(&nome(&g.cartella));
    let del_gioco = |k: &String| *k == gioco || *k == della_cartella;
    // «Vela_DX12_x64» e' Vela. Ma «Area64» di «Area 64» resta intero: quel numero e' del nome
    let senza_code = |p: &Path, versioni: &[&str]| {
        let mut k = anticheat::chiave(&a_mano::senza_estensione(p));
        while !del_gioco(&k) {
            let Some(senza) = QUANTI_BIT.iter().chain(versioni).find_map(|c| k.strip_suffix(*c)).filter(|s| !s.is_empty()) else { break };
            k = senza.to_string();
        }
        k
    };
    let nudo = |p: &Path| senza_code(p, &QUALE_VERSIONE);
    let senza_bit = |p: &Path| senza_code(p, &[]);
    // «AnticoKit.exe» a 64 bit accanto ad «Antico.exe» a 32: e' uno strumento, e una libreria a 64 bit messa li'
    // non farebbe piu' partire il gioco
    let gioco_a_32 = |scelto: &Path| {
        let accanto = fs::read_dir(scelto.parent()?).ok()?.flatten().map(|v| v.path()).filter(|_| !del_gioco(&nudo(scelto)));
        accanto.filter(|p| suffisso_minuscolo(p) == ".exe" && del_gioco(&senza_bit(p))).find(|p| a_64_bit(p) == Some(false))
    };
    let trovato = || cerca(&buono).map(|p| if a_64_bit(&p) == Some(true) { gioco_a_32(&p).unwrap_or(p) } else { p });
    let Some(primo) = del_negozio.clone().filter(|p| !di_contorno(p)).or_else(trovato) else {
        return del_negozio.or_else(|| cerca(&programma));
    };
    if a_64_bit(&primo) != Some(false) {
        return Some(primo);
    }
    // a 32 bit: puo' essercene anche uno a 64, che si chiama come lui o come il gioco («Due_x64», «FF9» in `x64`).
    // Un altro programma a 64 bit no, nemmeno se e' piu' grosso: e' uno strumento, e il gioco resta a 32
    let suo = nudo(&primo);
    // «Molo.exe» a 64 bit accanto a «MoloGame.exe» a 32: il gioco e' quello col nome piu' lungo, l'altro lo fa partire
    let parente = |p: &Path| {
        let k = nudo(p);
        let lo_fa_partire = k == suo && senza_bit(p) == k && senza_bit(&primo) != k;
        !k.is_empty() && !lo_fa_partire && (k == suo || del_gioco(&k))
    };
    cerca(&|p: &Path| buono(p) && a_64_bit(p) == Some(true) && parente(p)).or(Some(primo))
}

/// Come finisce il nome di un programma che esiste in due versioni: «Gioco64», «Gioco_x64», «Gioco32». Le piu'
/// lunghe prima.
const QUANTI_BIT: [&str; 10] = ["x8664", "win64", "amd64", "64bit", "win32", "32bit", "x64", "x86", "64", "32"];
/// ... o in una per ogni libreria grafica («Gioco_DX12»), o accanto a quello che lo fa partire («GiocoGame»).
const QUALE_VERSIONE: [&str; 8] = ["vulkan", "d3d11", "d3d12", "dx10", "dx11", "dx12", "dx9", "game"];

/// Quello che si e' messo in questa cartella: dal registro, o dal segno lasciato li' accanto quando il percorso non
/// e' piu' quello (un disco che ha cambiato lettera, una libreria spostata). `None` anche se il registro ce l'ha ma
/// dei file non ce n'e' nessuno: il gioco e' stato tolto e rimesso.
fn nostro_in(cartella: &Path, messi: &[Registrato]) -> Option<Registrato> {
    let k = chiave(cartella);
    let m = match messi.iter().find(|m| chiave(&m.cartella) == k) {
        Some(m) => m.clone(),
        None => segno(cartella)?,
    };
    m.file.iter().any(|(n, _)| cartella.join(n).symlink_metadata().is_ok()).then_some(m)
}

/// Il segno accanto al gioco. Sta fuori dai nostri dati, puo' averlo scritto chiunque: valgono solo i nomi che
/// mettiamo noi, e la cartella e' questa.
fn segno(cartella: &Path) -> Option<Registrato> {
    let mut testo = String::new();
    fs::File::open(cartella.join(SEGNO)).ok()?.take(64 * 1024).read_to_string(&mut testo).ok()?;
    let mut m: Registrato = serde_json::from_str(&testo).ok()?;
    if m.programma.contains(['/', '\\', ':']) {
        m.programma.clear();
    }
    let di_unity = UNITY_FILE.map(|n| format!("{AGGIUNTE}/{n}"));
    m.file.retain(|(n, _)| n == ENTRATA || n == FSR_DLL || LIBERI[1..].contains(&n.as_str()) || di_unity.contains(n));
    m.cartella = cartella.to_path_buf();
    Some(m)
}

/// Dov'era quando si e' messo, secondo il segno accanto al gioco.
pub fn messo_quando_era_in(cartella: &Path) -> Option<PathBuf> {
    serde_json::from_str::<Registrato>(&fs::read_to_string(cartella.join(SEGNO)).ok()?).ok().map(|m| m.cartella)
}

fn messo_in(cartella: &Path, messi: &[Registrato]) -> Messo {
    if nostro_in(cartella, messi).is_some() {
        Messo::DaQui
    } else if cartella.join(INI).exists() {
        Messo::DaAltri
    } else {
        Messo::No
    }
}

/// L'anti-cheat nella cartella del programma o in quelle sopra: Unreal lo tiene in cima, il programma sta in fondo.
/// Se la cartella del gioco si sa, piu' su non si sale: li' ci sono gli altri giochi e gli strumenti del negozio (su
/// Linux Steam tiene «Proton EasyAntiCheat Runtime» accanto ai giochi, e ogni gioco sembrerebbe averne uno). Se
/// l'abbiamo indovinata si sale anche da lei: il programma puo' stare tanto piu' sotto. Nemmeno dove Steam tiene i
/// giochi si guarda.
pub fn anticheat_intorno(sa: &Sa) -> Option<String> {
    let programma = sa.programma.as_deref()?;
    let cartella = programma.parent()?;
    let dentro = anticheat::di(&nome(cartella), None, Some(cartella), &|| false).into_iter().next();
    let chiave_di = |d: &Path| PathBuf::from(chiave(d));
    let indovinata = sa.sua.as_deref().filter(|_| sa.indovinata);
    // un programma che sta fuori dalla cartella del gioco: non si sa dov'e' il gioco, si sale come sempre
    let limite = sa.sua.as_deref().filter(|_| !sa.indovinata).map(chiave_di).filter(|l| chiave_di(cartella).starts_with(l));
    let di_steam = |d: &Path| nome(d).eq_ignore_ascii_case("common") && d.parent().is_some_and(|s| nome(s).eq_ignore_ascii_case("steamapps"));
    let si_guarda = |d: &Path| limite.as_ref().is_none_or(|l| chiave_di(d).starts_with(l)) && !crate::spazio::disco::intoccabile(d) && !di_steam(d);
    let sopra = |da: &Path| {
        for d in da.ancestors().skip(1).take(4).take_while(|d| si_guarda(d)) {
            // una cartella dell'utente puo' essere Download o quella del gioco: li' un installatore scaricato non dice
            // niente, e piu' su non si va
            let dell_utente = a_mano::di_tutto(d);
            let una = |v: fs::DirEntry| {
                let (n, cartella) = (v.file_name().to_string_lossy().to_lowercase(), v.file_type().ok()?.is_dir());
                let scaricato = dell_utente && !cartella && (n.contains("setup") || n.contains("install"));
                anticheat::da_nome(&n, cartella).filter(|_| !scaricato)
            };
            let trovato = fs::read_dir(d).into_iter().flatten().flatten().find_map(una);
            if trovato.is_some() || dell_utente {
                return trovato.map(String::from);
            }
        }
        None
    };
    // il nome nell'elenco puo' essere quello di una cartella di dentro («_retail_» di Overwatch), o averlo cambiato
    // l'utente: valgono anche quello del programma e delle cartelle intorno
    let dal_nome = || {
        let sopra = cartella.ancestors().take(5).take_while(|d| si_guarda(d) && !a_mano::di_tutto(d));
        let nomi = [a_mano::senza_estensione(programma), nome(indovinata?)].into_iter().chain(sopra.map(nome));
        nomi.into_iter().find_map(|n| anticheat::di(&n, None, None, &|| false).into_iter().next())
    };
    dentro.or_else(dal_nome).or_else(|| sopra(cartella)).or_else(|| sopra(indovinata?))
}

/// Perche' qui OptiScaler non si mette; `None` = si puo'.
pub fn perche_no(anticheat: &[String], sa: &Sa) -> Option<String> {
    if ambiente::mac() {
        return Some(t("OptiScaler funziona solo con i giochi per Windows, su Windows o su Linux con Proton."));
    }
    // prima di tutto il resto: chi legge «non e' a 64 bit» sceglie un altro programma.
    // L'elenco puo' essere vecchio, e di un gioco aggiunto a mano la cartella non si era guardata
    if let Some(quale) = anticheat.first().cloned().or_else(|| anticheat_intorno(sa)) {
        if sa.messo == Messo::DaQui {
            return Some(tf("Adesso questo gioco ha un anti-cheat ({0}): prima di giocare togli OptiScaler, rischi il ban.", &[&quale]));
        }
        return Some(tf("Questo gioco ha un anti-cheat ({0}): qui non lo metto, rischieresti il ban.", &[&quale]));
    }
    let Some(programma) = &sa.programma else {
        return Some(t("Non ho trovato il programma del gioco: sceglilo tu con «Scegli il programma...»."));
    };
    let Some(cartella) = programma.parent() else { return Some(t("Questo file non è un programma per Windows.")) };
    match a_64_bit(programma) {
        Some(true) => {}
        Some(false) => return Some(t("Il gioco non è a 64 bit: OptiScaler non funziona.")),
        None => return Some(t("Questo file non è un programma per Windows.")),
    }
    if let Some(v) = sa.vecchio {
        let perche = v.perche();
        return Some(if sa.messo == Messo::DaQui { format!("{perche} {}", t("Qui non serve: toglilo.")) } else { perche });
    }
    match sa.messo {
        Messo::DaQui => return Some(t("OptiScaler c'è già.")),
        Messo::DaAltri => return Some(t("OptiScaler c'è già, ma non l'ha messo Master Organizer: non lo tocco.")),
        Messo::No => {}
    }
    if sa.anr != Messo::No {
        return Some(t("Qui c'è già ANR: i due insieme non si mettono, togli prima quello."));
    }
    if cartella.join("Engine").is_dir() {
        return Some(t("Accanto a questo programma c'è la cartella Engine: di solito è solo un lanciatore, e il gioco vero sta più sotto, in Binaries\\Win64. Sceglilo tu con «Scegli il programma...»."));
    }
    if cartella.join(ENTRATA).symlink_metadata().is_ok() {
        return Some(tf("Accanto al gioco c'è già un {0} di un altro programma (per esempio ReShade): non lo sostituisco.", &[&ENTRATA]));
    }
    None
}

// --- il registro di quello che si e' messo --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Registrato {
    /// il gioco, com'era scritto nell'elenco
    #[serde(default)]
    pub nome: String,
    pub cartella: PathBuf,
    /// il nome del programma accanto a cui sta
    #[serde(default)]
    pub programma: String,
    pub versione: String,
    /// quello che si e' messo, con la sua impronta: per primo quello che accende tutto
    pub file: Vec<(String, String)>,
    /// la cartella delle aggiunte non c'era
    #[serde(default)]
    pub con_cartella: bool,
    /// l'impronta del file che c'era al posto del primo, salvato da parte (solo [`anr`])
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub originale: Option<String>,
}

fn registro() -> PathBuf {
    ambiente::cartella_dati().join("giochi_optiscaler.json")
}

fn carica() -> Esito<Vec<Registrato>> {
    let testo = match fs::read_to_string(registro()) {
        Ok(x) => x,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&testo).map_err(|_| Errore::valore(tf("L'elenco dei giochi con OptiScaler non si legge: non lo tocco.\n{0}", &[&registro().display()])))
}

/// Dove l'abbiamo messo: anche sui dischi staccati, ma non dove i file sono spariti insieme al gioco.
pub fn messi() -> Esito<Vec<Registrato>> {
    let mut v = carica()?;
    let c_e = |m: &Registrato| !m.cartella.is_dir() || nostro_in(&m.cartella, std::slice::from_ref(m)).is_some();
    v.retain(c_e);
    Ok(v)
}

/// Via dal registro un gioco che non c'e' piu'. Se il suo disco e' solo staccato, quando torna il segno accanto al
/// gioco dice ancora che OptiScaler e' nostro.
pub fn dimentica(cartella: &Path) -> Esito<()> {
    let k = chiave(cartella);
    modifica(|v| v.retain(|x| chiave(&x.cartella) != k))
}

fn modifica(cambia: impl FnOnce(&mut Vec<Registrato>)) -> Esito<()> {
    let f = registro();
    condiviso::sotto_lucchetto(&f, || {
        let mut v = carica()?;
        cambia(&mut v);
        let testo = serde_json::to_string_pretty(&v).map_err(|e| Errore::valore(e.to_string()))?;
        Ok(condiviso::scrivi(&f, &testo)?)
    })?
}

// --- i file da mettere ----------------------------------------------------------------------------------

fn esa(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(dati: &[u8]) -> String {
    esa(Sha256::digest(dati))
}

/// Dove si tengono, scaricati una volta sola.
fn deposito() -> PathBuf {
    ambiente::cartella_dati().join("OptiScaler").join(DEPOSITO)
}

/// I file, se nel deposito ci sono tutti e sono ancora quelli.
fn magazzino(nomi: &[&str]) -> Option<Vec<(String, Vec<u8>)>> {
    let impronte: HashMap<String, String> = serde_json::from_slice(&fs::read(deposito().join("impronte.json")).ok()?).ok()?;
    nomi.iter()
        .map(|n| {
            let dati = fs::read(deposito().join(n)).ok()?;
            (impronte.get(*n) == Some(&sha256(&dati))).then(|| (n.to_string(), dati))
        })
        .collect()
}

fn conserva(file: &[(String, Vec<u8>)]) -> Esito<()> {
    let d = deposito();
    fs::create_dir_all(&d)?;
    let elenco = d.join("impronte.json");
    let mut impronte: HashMap<String, String> = fs::read(&elenco).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default();
    for (n, dati) in file {
        fs::write(d.join(n), dati)?;
        impronte.insert(n.clone(), sha256(dati));
    }
    let testo = serde_json::to_string(&impronte).map_err(|e| Errore::valore(e.to_string()))?;
    Ok(condiviso::scrivi(&elenco, &testo)?)
}

pub(super) fn scarica(f: &Fonte, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<Vec<u8>> {
    let r = Richiesta::get(f.url)
        .intestazione("User-Agent", &format!("Organizer/{}", crate::VERSIONE))
        .tempo(Duration::from_secs(60))
        .tetto(f.byte);
    let mut dati = Vec::new();
    rete::scarica_su(&r, &mut dati, &mut |fatti, totale| {
        av(fatti, totale.unwrap_or(f.byte as u64));
        !ferma.richiesto()
    })
    .map_err(|e| if ferma.richiesto() { Errore::Annullato } else { Errore::valore(ffmpeg::testo_rete(&e)) })?;
    let giusto = match crate::innesto!("giochi.impronte", HashMap<&'static str, String>) {
        Some(finte) => finte.get(f.url) == Some(&sha256(&dati)),
        None => f.impronta.e_di(&dati),
    };
    if giusto { Ok(dati) } else { Err(Errore::valore(t("il file scaricato non corrisponde all'impronta: non installato"))) }
}

/// Dall'archivio 7z solo i file con questi nomi, in qualunque cartella.
fn dal_7z(dati: &[u8], nomi: &[&str], ferma: &Ferma) -> Esito<Vec<(String, Vec<u8>)>> {
    use sevenz_rust2::{ArchiveReader, Password};
    let rotto = |_| Errore::valore(t("archivio non valido"));
    let mut a = ArchiveReader::new(Cursor::new(dati), Password::empty()).map_err(rotto)?;
    let mut fuori: Vec<(String, Vec<u8>)> = Vec::new();
    a.for_each_entries(|voce, leggi| {
        if ferma.richiesto() {
            return Ok(false);
        }
        let suo = voce.name().rsplit(['/', '\\']).next().unwrap_or_default();
        if let Some(n) = nomi.iter().find(|n| !voce.is_directory() && n.eq_ignore_ascii_case(suo))
            && !fuori.iter().any(|(x, _)| x == n)
        {
            let mut b = Vec::new();
            leggi.take(TETTO).read_to_end(&mut b)?;
            fuori.push((n.to_string(), b));
        } else {
            // in un archivio compatto si legge tutto in fila, anche quello che non serve
            std::io::copy(leggi, &mut std::io::sink())?;
        }
        Ok(true)
    })
    .map_err(rotto)?;
    if ferma.richiesto() { Err(Errore::Annullato) } else { Ok(fuori) }
}

/// `chiave=valore` dentro `[sezione]`, al posto di quella che c'e'. `None` = non c'e'.
fn imposta(ini: &str, sezione: &str, chiave: &str, valore: &str) -> Option<String> {
    let (mut dentro, mut fatto) = (false, false);
    let righe = ini.split_inclusive('\n').map(|r| {
        let pulita = r.trim();
        if pulita.starts_with('[') {
            dentro = pulita.trim_matches(['[', ']']).eq_ignore_ascii_case(sezione);
        }
        let sua = dentro && !fatto && pulita.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(chiave));
        if !sua {
            return r.to_string();
        }
        fatto = true;
        let fine = &r[r.trim_end_matches(['\r', '\n']).len()..];
        format!("{chiave}={valore}{fine}")
    });
    let nuovo: String = righe.collect();
    fatto.then_some(nuovo)
}

/// I file liberi, presi dal deposito o scaricati, col nome che avranno accanto al gioco.
fn pezzi(unity: bool, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<Vec<(String, Vec<u8>)>> {
    let manca = |n: &str| Errore::valore(tf("l'archivio non contiene {0}", &[&n]));
    // fakenvapi serve solo sulle schede non NVIDIA: se un giorno non ci fosse, il resto va lo stesso
    let mut tutti = match magazzino(&LIBERI).or_else(|| magazzino(&LIBERI[..2])) {
        Some(x) => x,
        None => {
            let v = dal_7z(&scarica(&OPTISCALER, ferma, av)?, &LIBERI, ferma)?;
            for n in &LIBERI[..2] {
                v.iter().find(|(x, _)| x == n).ok_or_else(|| manca(n))?;
            }
            conserva(&v)?;
            v
        }
    };
    match magazzino(&[FSR_DLL]) {
        Some(x) => tutti.extend(x),
        None => {
            let v = vec![(FSR_DLL.to_string(), scarica(&FSR, ferma, av)?)];
            conserva(&v)?;
            tutti.extend(v);
        }
    }
    if unity {
        let v = match magazzino(&UNITY_FILE) {
            Some(x) => x,
            None => {
                let zip = scarica(&UNITY, ferma, av)?;
                let di = |n: &str| Ok::<_, Errore>((n.to_string(), dallo_zip(&zip, n).map_err(Errore::valore)?));
                let v = UNITY_FILE.into_iter().map(di).collect::<Esito<Vec<_>>>()?;
                conserva(&v)?;
                v
            }
        };
        tutti.extend(v.into_iter().map(|(n, d)| (format!("{AGGIUNTE}/{n}"), d)));
    }
    for (n, dati) in &mut tutti {
        if n == INI {
            let mut testo = String::from_utf8(std::mem::take(dati)).map_err(|_| Errore::valore(t("archivio non valido")))?;
            // di suo su DirectX 12 userebbe XeSS, che non e' libero e qui non c'e'; e cercherebbe da solo le versioni nuove
            // l'Agility SDK di Microsoft e' chiusa e resta fuori: su Windows 10 la accenderebbe da solo, e senza i
            // suoi file i giochi DirectX 12 non partono
            let mut voci = vec![("Upscalers", "Dx12Upscaler", "fsr31"), ("FSR", "FsrAgilitySDKUpgrade", "false"), ("Hotfix", "CheckForUpdate", "false")];
            if unity {
                voci.push(("Plugins", "LoadAsiPlugins", "true"));
            }
            for (s, c, v) in voci {
                testo = imposta(&testo, s, c, v).ok_or_else(|| manca(c))?;
            }
            *dati = testo.into_bytes();
        } else if n == LIBERI[0] {
            *n = ENTRATA.to_string();
        }
    }
    // per primo quello che accende tutto: si mette per ultimo e si toglie per primo
    tutti.sort_by_key(|(n, _)| n != ENTRATA);
    Ok(tutti)
}

/// C'e' il driver di una scheda NVIDIA (lo stesso controllo dell'installazione di OptiScaler).
pub fn nvidia() -> bool {
    crate::innesto!("giochi.nvidia", bool).unwrap_or_else(|| {
        let di_windows = ambiente::variabile_piena("SystemRoot").map(|d| Path::new(&d).join(r"System32\nvapi64.dll"));
        if ambiente::windows() { di_windows.is_some_and(|p| p.exists()) } else { Path::new("/proc/driver/nvidia/version").exists() }
    })
}

// --- mettere e togliere ---------------------------------------------------------------------------------

/// Il nome che ha mentre si scrive.
fn a_meta(p: &Path) -> PathBuf {
    let mut n = p.as_os_str().to_owned();
    n.push(A_META);
    n.into()
}

/// Un file nuovo; se c'e' gia' non si tocca. Prende il suo nome solo quando e' intero: una `dxgi.dll` a meta'
/// non farebbe partire il gioco.
fn crea(p: &Path, dati: &[u8]) -> std::io::Result<()> {
    let prima = a_meta(p);
    let mut f = fs::File::options().write(true).create(true).truncate(true).open(&prima)?;
    let scritto = f.write_all(dati).and_then(|()| f.sync_all());
    drop(f);
    let messo = scritto.and_then(|()| crate::sicuro::rinomina_esclusiva(&prima, p));
    if messo.is_err() {
        let _ = fs::remove_file(&prima);
    }
    messo
}

/// Mette OptiScaler accanto al programma del gioco. `unity`: anche l'aggiunta per i giochi Unity che non hanno niente.
/// Si aggiungono solo file nuovi; se qualcosa va storto si toglie quello che si era messo.
pub fn metti(g: &Gioco, sa: &Sa, unity: bool, ferma: &Ferma, av: &dyn Fn(u64, u64)) -> Esito<()> {
    let Some((programma, cartella)) = sa.programma.as_deref().and_then(|p| Some((p, p.parent()?.to_path_buf()))) else {
        return Err(Errore::valore(perche_no(&g.anticheat, sa).unwrap_or_default()));
    };
    // si riguarda adesso: l'elenco puo' essere di ieri, e intanto Steam puo' aver detto di un anti-cheat
    if let Some(no) = perche_no(&anticheat_di_adesso(g, ferma), &Sa { messo: messo_in(&cartella, &carica()?), anr: anr::messo_in(&cartella), ..sa.clone() }) {
        return Err(Errore::valore(no));
    }
    let mut pezzi = pezzi(unity, ferma, av)?;
    // l'FSR del gioco, se sta proprio qui, resta il suo; e con una scheda NVIDIA la NVAPI finta non ci vuole
    pezzi.retain(|(n, _)| !(n == FSR_DLL && cartella.join(n).exists() || n.starts_with("fakenvapi") && nvidia()));
    if let Some((n, _)) = pezzi.iter().find(|(n, _)| cartella.join(n).symlink_metadata().is_ok()) {
        return Err(Errore::valore(tf("Accanto al gioco c'è già un {0} di un altro programma (per esempio ReShade): non lo sostituisco.", &[n])));
    }
    let aggiunte = cartella.join(AGGIUNTE);
    let m = Registrato {
        nome: g.nome.clone(),
        cartella: cartella.clone(),
        programma: nome(programma),
        versione: VERSIONE.to_string(),
        file: pezzi.iter().map(|(n, d)| (n.clone(), sha256(d))).collect(),
        con_cartella: unity && !aggiunte.exists(),
        originale: None,
    };
    // prima si scrive cosa si mette: interrotti a meta', «togli» sa cosa togliere
    let k = chiave(&cartella);
    let testo = serde_json::to_string_pretty(&m).map_err(|e| Errore::valore(e.to_string()))?;
    modifica(|v| {
        // una voce di prima, coi file spariti insieme al gioco
        v.retain(|x| chiave(&x.cartella) != k);
        v.push(m.clone());
    })?;
    let scritti = (|| {
        let _ = fs::remove_file(cartella.join(SEGNO)); // come sopra: qui di nostro non c'e' piu' niente
        crea(&cartella.join(SEGNO), testo.as_bytes())?;
        if unity {
            fs::create_dir_all(&aggiunte)?;
        }
        pezzi.iter().rev().try_for_each(|(n, d)| crea(&cartella.join(n), d))
    })();
    if let Err(e) = scritti {
        // tutti i nomi erano liberi un attimo fa: quello che c'e' con la nostra impronta e' nostro. Se e' sparita
        // la cartella (un disco staccato) non si e' tolto niente, e la voce resta
        if cartella.is_dir() && leva(&m).is_ok() {
            modifica(|v| v.retain(|x| chiave(&x.cartella) != k))?;
        }
        return Err(Errore::valore(tf("Non riesco a scrivere nella cartella del gioco: {0}. Se il gioco è aperto chiudilo; se sta in una cartella protetta, avvia Master Organizer come amministratore.", &[&e])));
    }
    Ok(())
}

/// Quelli che si sapevano, piu' quelli che si sanno adesso ([`super::online`] e l'elenco scaricato).
fn anticheat_di_adesso(g: &Gioco, ferma: &Ferma) -> Vec<String> {
    let fresco = super::trova().giochi.into_iter().find(|x| (x.negozio, &x.id) == (g.negozio, &g.id));
    let mut adesso = [fresco.unwrap_or_else(|| g.clone())];
    super::online::riporta(&mut adesso);
    let [mut adesso] = adesso;
    super::riconosci(&mut adesso, ferma);
    let nuovi: Vec<String> = adesso.anticheat.into_iter().filter(|a| !g.anticheat.contains(a)).collect();
    g.anticheat.iter().cloned().chain(nuovi).collect()
}

/// Toglie i file messi. Quelli che nel frattempo sono diventati altri restano, e si dice quali.
fn leva(m: &Registrato) -> std::io::Result<Vec<PathBuf>> {
    let mut rimasti = Vec::new();
    for (n, impronta) in &m.file {
        let p = m.cartella.join(n);
        let _ = fs::remove_file(a_meta(&p));
        let dati = match fs::read(&p) {
            Ok(d) => d,
            // al posto della cartella c'e' un file: su Linux e' un errore suo
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => continue,
            Err(e) => return Err(e),
        };
        // le impostazioni le riscrive OptiScaler dal suo menu
        if n.ends_with(".ini") || sha256(&dati) == *impronta {
            fs::remove_file(&p)?;
        } else {
            rimasti.push(p);
        }
    }
    for n in RESTI {
        let _ = fs::remove_file(m.cartella.join(n));
    }
    if m.con_cartella {
        let _ = fs::remove_dir(m.cartella.join(AGGIUNTE)); // solo se e' vuota
    }
    // per ultimo: finche' c'e' qualcosa di nostro si deve poter riconoscere
    let _ = fs::remove_file(a_meta(&m.cartella.join(SEGNO)));
    match fs::remove_file(m.cartella.join(SEGNO)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(rimasti),
    }
}

/// Toglie OptiScaler dalla cartella di un gioco. Ritorna i file che non ha tolto perche' non sono piu' quelli messi.
pub fn togli(cartella: &Path) -> Esito<Vec<PathBuf>> {
    let k = chiave(cartella);
    let messi = carica()?;
    if !cartella.is_dir() {
        return Err(Errore::valore(tf("La cartella del gioco non c'è: se il disco è staccato, ricollegalo e riprova.\n{0}", &[&cartella.display()])));
    }
    let dal_registro = messi.iter().find(|m| chiave(&m.cartella) == k).cloned();
    let Some(m) = dal_registro.or_else(|| segno(cartella)) else {
        // l'ha gia' tolto un'altra copia del programma
        if !cartella.join(INI).exists() {
            return Ok(Vec::new());
        }
        return Err(Errore::valore(t("OptiScaler c'è già, ma non l'ha messo Master Organizer: non lo tocco.")));
    };
    let prima = messo_quando_era_in(cartella).filter(|d| !d.is_dir()).map(|d| chiave(&d));
    let rimasti = leva(&m).map_err(|e| Errore::valore(tf("Non riesco a togliere tutto: {0}. Chiudi il gioco e riprova.", &[&e])))?;
    // via anche la voce di dove stava prima che il percorso cambiasse
    modifica(|v| v.retain(|x| Some(chiave(&x.cartella)) != prima && chiave(&x.cartella) != k))?;
    Ok(rimasti)
}

#[cfg(any(test, feature = "prova"))]
#[path = "upscaler_finto.rs"]
pub mod finto;
#[cfg(test)]
#[path = "upscaler_prove.rs"]
mod prove;
