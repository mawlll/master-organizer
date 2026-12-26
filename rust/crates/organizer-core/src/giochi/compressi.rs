// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! I giochi che l'utente vuole tenere compressi: un aggiornamento riscrive i file, che tornano normali, e qui si
//! ricomprimono da soli. Come si comprime, e cosa non si tocca, sta in [`super::comprimi`].

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::comprimi::{self, Avanza, Fatto};
use super::{Gioco, Stato, chiave, tempo};
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::t;
use crate::{ambiente, condiviso, tf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Voce {
    nome: String,
    cartella: PathBuf,
    /// com'era la cartella finito di comprimerla ([`impronta`])
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fatta: Option<String>,
    /// com'era all'ultimo sguardo: finche' cambia, l'aggiornamento non e' finito
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vista: Option<String>,
    /// i giri finiti con dei file occupati o negati: dopo un po' ci si accontenta
    #[serde(default, skip_serializing_if = "nessuno")]
    tentativi: u8,
}

/// Quante volte si riprova coi file che non si sono lasciati comprimere.
const TENTATIVI: u8 = 3;

fn nessuno(n: &u8) -> bool {
    *n == 0
}

type Voci = BTreeMap<String, Voce>;

fn file() -> PathBuf {
    ambiente::cartella_dati().join("giochi_compressi.json")
}

/// Quando e' stato scritto l'ultima volta il loro elenco.
pub fn quando() -> Option<std::time::SystemTime> {
    std::fs::metadata(file()).ok()?.modified().ok()
}

fn carica() -> Esito<Voci> {
    let f = file();
    match std::fs::read_to_string(&f) {
        Ok(x) => serde_json::from_str(&x).map_err(|_| Errore::valore(tf("Il file coi giochi da tenere compressi non si legge: non lo tocco.\n{0}", &[&f.display()]))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Voci::new()),
        Err(e) => Err(e.into()),
    }
}

fn modifica(cambia: impl FnOnce(&mut Voci)) -> Esito<()> {
    let f = file();
    condiviso::sotto_lucchetto(&f, || {
        let mut v = carica()?;
        let prima = v.clone();
        cambia(&mut v);
        if v != prima {
            condiviso::scrivi(&f, &serde_json::to_string_pretty(&v).map_err(|e| Errore::valore(e.to_string()))?)?;
        }
        Ok(())
    })?
}

/// I giochi da tenere compressi: come li scrive [`di`], e la loro cartella.
pub fn tenuti() -> Esito<Vec<(String, PathBuf)>> {
    Ok(carica()?.into_iter().map(|(k, v)| (k, v.cartella)).collect())
}

/// Anche con la cartella che non c'e' piu', quando [`di`] la scrive in un altro modo.
pub fn e_fra(tenuti: &[(String, PathBuf)], g: &Gioco) -> bool {
    let suo = di(g);
    tenuti.iter().any(|(k, c)| *k == suo || *c == g.cartella)
}

pub fn di(g: &Gioco) -> String {
    chiave(&g.cartella)
}

/// Mette o toglie un gioco. Togliendolo, quello che e' compresso resta compresso.
pub fn tieni(g: &Gioco, si: bool) -> Esito<()> {
    modifica(|v| {
        if si {
            v.entry(di(g)).or_insert_with(|| Voce { nome: g.nome.clone(), cartella: g.cartella.clone(), ..Voce::default() });
        } else {
            let suo = di(g);
            v.retain(|k, x| *k != suo && x.cartella != g.cartella);
        }
    })
}

/// Quanti file, quanti byte e la data del piu' nuovo: comprimere non li cambia, un aggiornamento si'.
fn impronta(cartella: &Path) -> String {
    let (mut quanti, mut byte, mut data) = (0u64, 0u64, 0u64);
    for passo in crate::sicuro::cammina(cartella, false, None) {
        // il file che ci mette Organizer ([`super::partita`]) non e' un aggiornamento del gioco
        let suoi = passo.file.iter().filter(|n| n.to_str() != Some(super::FILE_DELLA_PARTITA));
        for m in suoi.filter_map(|n| std::fs::symlink_metadata(passo.cartella.join(n)).ok()) {
            let sua = m.modified().ok().and_then(|x| x.duration_since(UNIX_EPOCH).ok()).map_or(0, |x| x.as_secs());
            (quanti, byte, data) = (quanti + 1, byte.wrapping_add(m.len()), data.max(sua));
        }
    }
    format!("{quanti}|{byte}|{data}")
}

/// I giochi da comprimere adesso ([`pronti`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pronti {
    pub giochi: Vec<Gioco>,
    /// il gioco aperto che fa rimandare tutto
    pub aspetto: Option<String>,
}

/// Quelli messi da poco, e quelli cambiati dall'ultima volta e fermi da uno sguardo all'altro. Con un gioco qualunque
/// aperto, nessuno: il disco serve a lui.
pub fn pronti() -> Esito<Pronti> {
    let mut voci = carica()?;
    if voci.is_empty() {
        return Ok(Pronti::default());
    }
    let trovati = super::trova();
    // spostato altrove, col collegamento al posto della cartella: e' sempre lui
    for g in trovati.giochi.iter().filter(|g| g.cartella.is_dir()) {
        if !voci.contains_key(&di(g))
            && let Some(k) = voci.iter().find(|(_, v)| v.cartella == g.cartella).map(|(k, _)| k.clone())
        {
            let sposta = |v: &mut Voci| _ = v.remove(&k).map(|x| v.insert(di(g), x));
            modifica(sposta)?;
            sposta(&mut voci);
        }
    }
    // disinstallato: non c'e' piu' niente da tenere. Con un disco staccato o un negozio che non si legge non si sa
    if trovati.scollegate.is_empty() && trovati.non_letti.is_empty() {
        let c_e = |k: &String, v: &Voce| trovati.giochi.iter().any(|g| di(g) == *k || g.cartella == v.cartella);
        let disco = |v: &Voce| v.cartella.ancestors().last().is_some_and(Path::is_dir);
        let via: Vec<String> = voci.iter().filter(|(k, v)| !c_e(k, v) && disco(v)).map(|(k, _)| k.clone()).collect();
        if !via.is_empty() {
            modifica(|v| v.retain(|k, _| !via.contains(k)))?;
            voci.retain(|k, _| !via.contains(k));
        }
    }
    let aspetto = tempo::si_gioca(&trovati.giochi);
    if aspetto.is_some() {
        // le cartelle non si guardano mentre si gioca: si dice solo se si sapeva gia' che c'era da fare
        let da_fare = voci.values().any(|v| v.fatta.is_none() || v.vista.is_some());
        return Ok(Pronti { giochi: Vec::new(), aspetto: aspetto.filter(|_| da_fare) });
    }
    let mut out = Pronti::default();
    // nella stessa cartella possono stare piu' giochi: finche' il negozio ne tocca uno, si aspetta
    let da_aspettare = |g: &&Gioco| !g.mista && !matches!(g.stato, Stato::Pronto | Stato::NonSiSa | Stato::SenzaProgramma);
    let occupate: Vec<String> = trovati.giochi.iter().filter(da_aspettare).map(di).collect();
    let mut viste: Vec<String> = Vec::new();
    for g in trovati.giochi {
        let Some(v) = voci.get(&di(&g)) else { continue };
        if occupate.contains(&di(&g)) || viste.contains(&di(&g)) {
            continue;
        }
        if g.mista || !matches!(g.stato, Stato::Pronto | Stato::NonSiSa) || !g.cartella.is_dir() {
            continue;
        }
        viste.push(di(&g));
        let ora = impronta(&g.cartella);
        if v.fatta.as_ref() == Some(&ora) {
            continue;
        }
        // appena messo si fa subito, se il negozio dice che non lo sta scaricando
        let subito = v.fatta.is_none() && v.vista.is_none() && g.stato == Stato::Pronto;
        if subito || v.vista.as_ref() == Some(&ora) {
            out.giochi.push(g);
        } else {
            modifica(|x| _ = x.get_mut(&di(&g)).map(|v| v.vista = Some(ora)))?;
        }
    }
    Ok(out)
}

/// Com'e' andata con un gioco.
pub struct Andata {
    pub nome: String,
    pub cartella: PathBuf,
    /// quanto occupa in meno adesso, tutto compreso
    pub liberati: Option<u64>,
    /// interrotto da un gioco, da un aggiornamento o dal poco spazio: si riprende da soli
    pub rimandato: bool,
    /// perche' non si e' nemmeno cominciato
    pub perche: Option<String>,
    /// `Err` = non si riprova piu': il gioco e' uscito dall'elenco, e questo e' il perche'
    pub esito: Result<Fatto, String>,
}

/// Lo si vuole ancora, il negozio non ci sta scrivendo e nessuno gioca.
fn via_libera(g: &Gioco) -> bool {
    si_continua(g, false) && carica().is_ok_and(|v| v.contains_key(&di(g))) && tempo::si_gioca(&super::trova().giochi).is_none()
}

/// Il lavoro gia' cominciato su un gioco puo' continuare: il negozio non ci scrive e lui non e' aperto.
pub(crate) fn si_continua(g: &Gioco, togli: bool) -> bool {
    // nella stessa cartella possono stare piu' giochi: devono andare bene tutti
    let mut qui = super::trova().giochi;
    qui.retain(|x| di(x) == di(g) && !x.mista && (togli || x.stato != Stato::SenzaProgramma));
    let bene = |x: &Gioco| if togli { x.stato != Stato::InScarico } else { matches!(x.stato, Stato::Pronto | Stato::NonSiSa) };
    (togli || !qui.is_empty()) && qui.iter().all(|x| bene(x) && tempo::si_gioca(std::slice::from_ref(x)).is_none())
}

/// Un gioco grande dura decine di minuti: ogni tanto si riguarda se `va` ancora, e se no il lavoro si ferma.
pub(crate) fn sorvegliato<T>(ferma: &Ferma, avanza: Avanza, va: &dyn Fn() -> bool, lavoro: impl FnOnce(&Ferma, Avanza) -> T) -> T {
    let ogni = crate::innesto!("giochi.via_libera", Duration).unwrap_or(Duration::from_secs(15));
    let (basta, visto) = (Ferma::nuovo(), Cell::new(Instant::now()));
    lavoro(&basta, &|fatti, totale| {
        avanza(fatti, totale);
        if !ferma.richiesto() && visto.get().elapsed() < ogni {
            return;
        }
        visto.set(Instant::now());
        if ferma.richiesto() || !va() {
            basta.ferma();
        }
    })
}

/// Comprime quelli di [`pronti`], uno alla volta.
pub fn comprimi(giochi: &[Gioco], ferma: &Ferma, avanza: Avanza) -> Esito<Vec<Andata>> {
    // prima di guardare le cartelle: se un altro ci sta lavorando sarebbe disco letto per niente
    let solo = match comprimi::uno_alla_volta() {
        Ok(x) => x,
        Err(e @ Errore::PerOra(_)) => {
            let rimandato = |g: &Gioco| Andata {
                nome: g.nome.clone(),
                cartella: g.cartella.clone(),
                liberati: None,
                rimandato: true,
                perche: Some(e.to_string()),
                esito: Ok(Fatto::default()),
            };
            return Ok(giochi.iter().map(rimandato).collect());
        }
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for g in giochi {
        if ferma.richiesto() {
            break;
        }
        // intanto puo' essere cominciato un aggiornamento, o una partita: se ne riparla al prossimo giro
        if !via_libera(g) {
            continue;
        }
        // un programma della sua cartella che non e' il gioco (un lanciatore, uno sfondo animato): si dice, o sembra fermo
        if crate::sposta_programmi::in_uso(&g.cartella) {
            out.push(Andata {
                nome: g.nome.clone(),
                cartella: g.cartella.clone(),
                liberati: None,
                rimandato: true,
                perche: Some(t("Il gioco è aperto: chiudilo e riprova.")),
                esito: Ok(Fatto::default()),
            });
            continue;
        }
        let prima = impronta(&g.cartella);
        let esito = comprimi::esamina(&g.cartella, ferma).and_then(|e| {
            if !e.vale_la_pena() {
                return Ok(Fatto::default());
            }
            sorvegliato(ferma, avanza, &|| via_libera(g), |basta, guarda| comprimi::comprimi_da(&solo, &e, basta, guarda))
        });
        let mut andata = Andata { nome: g.nome.clone(), cartella: g.cartella.clone(), liberati: None, rimandato: false, perche: None, esito: Ok(Fatto::default()) };
        match esito {
            Err(Errore::Annullato) => break,
            Err(e @ (Errore::Valore(_) | Errore::Esecuzione(_))) => {
                tieni(g, false)?;
                andata.esito = Err(e.to_string());
            }
            // aperto, poco spazio, il disco che non risponde: si riprova
            Err(e) => (andata.rimandato, andata.perche) = (true, Some(e.to_string())),
            Ok(x) => {
                if x != Fatto::default() {
                    super::analizzati::dimentica(&g.cartella);
                }
                andata.rimandato = (x.fermato && !ferma.richiesto()) || x.pieno;
                let intero = !x.fermato && !x.pieno && x.non_visti.is_empty() && impronta(&g.cartella) == prima;
                modifica(|v| {
                    let Some(v) = v.get_mut(&di(g)) else { return };
                    if intero && (x.non_riusciti.is_empty() || v.tentativi + 1 >= TENTATIVI) {
                        (v.fatta, v.vista, v.tentativi) = (Some(prima), None, 0);
                    } else {
                        // a meta', o coi file occupati: si riprende al prossimo giro, se intanto non cambia
                        v.vista = Some(prima);
                        v.tentativi += u8::from(intero);
                    }
                })?;
                if x == Fatto::default() {
                    continue;
                }
                andata.esito = Ok(x);
            }
        }
        andata.liberati = comprimi::liberati_da(&g.cartella, true, &Ferma::nuovo());
        out.push(andata);
    }
    Ok(out)
}

#[cfg(test)]
mod prove {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::ambiente::Sistema;
    use crate::giochi::registro::{Finto, Ramo, Registro};
    use crate::giochi::tempo::ApertiFinti;
    use crate::prova::Prova;

    fn righe(n: usize) -> Vec<u8> {
        (0..n).flat_map(|i| format!("riga numero {i} di un file di gioco\r\n").into_bytes()).collect()
    }

    /// Un gioco di Steam, dentro la cartella del collaudo.
    fn pronto(p: &Prova) -> Arc<Mutex<Vec<PathBuf>>> {
        p.sistema(Sistema::Windows);
        p.casa(&p.d.join("casa"));
        for v in ["ProgramData", "ProgramFiles(x86)", "APPDATA"] {
            p.ambiente(v, Some(&p.d.join("vuota").display().to_string()));
        }
        p.innesta("spazio.unita", Vec::<crate::spazio::disco::Unita>::new());
        let reg = Arc::new(Finto::default());
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
        let come: Arc<dyn Registro> = reg;
        p.innesta("giochi.registro", come);
        stato(p, 4);
        p.file_byte("Steam/steamapps/common/Alfa/dati.pak", &righe(20_000));
        p.file("Steam/steamapps/common/Alfa/alfa.exe", "MZ");
        let aperti = Arc::new(Mutex::new(Vec::new()));
        let a = aperti.clone();
        let finti: ApertiFinti = Arc::new(move || a.lock().unwrap().clone());
        p.innesta("giochi.aperti", finti);
        aperti
    }

    fn stato(p: &Prova, bit: u32) {
        p.file(
            "Steam/steamapps/appmanifest_9999940.acf",
            &format!("\"AppState\"\n{{\n\"appid\" \"9999940\"\n\"name\" \"Alfa\"\n\"StateFlags\" \"{bit}\"\n\"installdir\" \"Alfa\"\n}}\n"),
        );
    }

    fn quanti() -> usize {
        pronti().unwrap().giochi.len()
    }

    #[test]
    fn si_aspetta_che_l_aggiornamento_sia_finito() {
        let p = Prova::nuova();
        let aperti = pronto(&p);
        assert_eq!(quanti(), 0, "nessuno lo ha chiesto");
        let g = super::super::trova().giochi.remove(0);
        tieni(&g, true).unwrap();
        assert_eq!((tenuti().unwrap(), quanti()), (vec![(di(&g), g.cartella.clone())], 1), "la prima volta subito");
        // come se fosse gia' compresso
        let fatta = impronta(&g.cartella);
        modifica(|v| v.values_mut().for_each(|v| v.fatta = Some(fatta.clone()))).unwrap();
        tieni(&g, true).unwrap();
        assert_eq!(quanti(), 0, "rimetterlo non lo fa ripartire da capo");
        // scritto con un'altra chiave, come prima di spostarlo su un altro disco: si ritrova dalla cartella
        modifica(|v| _ = v.remove(&di(&g)).map(|x| v.insert("altrove".into(), x))).unwrap();
        assert_eq!((quanti(), tenuti().unwrap()), (0, vec![(di(&g), g.cartella.clone())]));
        // finito, e si gioca: non c'e' niente da aspettare
        aperti.lock().unwrap().push(g.cartella.join("alfa.exe"));
        assert_eq!(pronti().unwrap(), Pronti::default());
        aperti.lock().unwrap().clear();
        // il negozio scrive ancora fra uno sguardo e l'altro
        p.file_byte("Steam/steamapps/common/Alfa/nuovo.pak", &righe(1000));
        assert_eq!(quanti(), 0);
        p.file_byte("Steam/steamapps/common/Alfa/nuovo.pak", &righe(2000));
        assert_eq!(quanti(), 0);
        stato(&p, 1026);
        assert_eq!(quanti(), 0, "Steam lo sta scaricando");
        stato(&p, 4);
        aperti.lock().unwrap().push(g.cartella.join("alfa.exe"));
        assert_eq!(quanti(), 0, "si sta giocando");
        assert_eq!(pronti().unwrap().aspetto.as_deref(), Some("Alfa"));
        aperti.lock().unwrap().clear();
        assert_eq!(quanti(), 1);
        tieni(&g, false).unwrap();
        assert!(tenuti().unwrap().is_empty() && quanti() == 0);
        std::fs::write(file(), "{ rotto").unwrap();
        assert!(pronti().is_err() && tieni(&g, true).is_err());
        assert_eq!(std::fs::read_to_string(file()).unwrap(), "{ rotto");
    }

    /// Half-Life e Counter-Strike stanno nella stessa cartella: se Steam ne scarica uno, l'altro aspetta.
    #[test]
    fn due_giochi_nella_stessa_cartella_aspettano_tutti_e_due() {
        let p = Prova::nuova();
        pronto(&p);
        let altro = |bit: u32| {
            p.file(
                "Steam/steamapps/appmanifest_9999941.acf",
                &format!("\"AppState\"\n{{\n\"appid\" \"9999941\"\n\"name\" \"Beta\"\n\"StateFlags\" \"{bit}\"\n\"installdir\" \"Alfa\"\n}}\n"),
            );
        };
        altro(4);
        let v = super::super::trova().giochi;
        assert_eq!(v.len(), 2);
        tieni(&v[0], true).unwrap();
        assert!(quanti() == 1 && via_libera(&v[0]), "la cartella una volta sola");
        altro(1026);
        assert!(quanti() == 0 && !via_libera(&v[0]));
    }

    #[cfg(windows)]
    #[test]
    fn comprime_e_dopo_l_aggiornamento_ricomprime() {
        let p = Prova::nuova();
        pronto(&p);
        let g = super::super::trova().giochi.remove(0);
        tieni(&g, true).unwrap();
        let giro = || comprimi(&pronti().unwrap().giochi, &Ferma::nuovo(), &|_, _| {}).unwrap();
        let fatti = |v: Vec<Andata>| v.into_iter().map(|a| a.esito.map(|x| x.file)).collect::<Vec<_>>();
        assert_eq!(fatti(giro()), [Ok(1)]);
        assert!(fatti(giro()).is_empty(), "non c'e' piu' niente da fare");
        let nuovo = p.file_byte("Steam/steamapps/common/Alfa/nuovo.pak", &righe(9000));
        assert!(fatti(giro()).is_empty(), "si aspetta un giro");
        assert_eq!(fatti(giro()), [Ok(1)]);
        assert_eq!(std::fs::read(nuovo).unwrap(), righe(9000));
        assert!(fatti(giro()).is_empty());
        // con l'aggiornamento arriva DirectStorage: si dice, e non si riprova
        p.file("Steam/steamapps/common/Alfa/dstorage.dll", "MZ");
        giro();
        let v = giro();
        assert!(v.len() == 1 && v[0].esito.as_ref().is_err_and(|e| e.contains("DirectStorage")));
        assert!(tenuti().unwrap().is_empty());
    }

    /// Un gioco aperto a meta' lavoro, i file occupati, il disco pieno: si riprende, e il gioco resta fra i tenuti.
    #[cfg(windows)]
    #[test]
    fn interrotto_si_riprende_e_non_esce_dall_elenco() {
        let p = Prova::nuova();
        let aperti = pronto(&p);
        p.file_byte("Steam/steamapps/common/Alfa/altro.pak", &righe(20_000));
        let g = super::super::trova().giochi.remove(0);
        tieni(&g, true).unwrap();
        p.innesta("giochi.via_libera", Duration::ZERO);
        let exe = g.cartella.join("alfa.exe");
        let giro = |avanza: Avanza| comprimi(&pronti().unwrap().giochi, &Ferma::nuovo(), avanza).unwrap();
        let v = giro(&|_, _| aperti.lock().unwrap().push(exe.clone()));
        assert!(v.len() == 1 && v[0].rimandato && v[0].esito.as_ref().is_ok_and(|x| x.fermato), "si apre il gioco: ci si ferma");
        aperti.lock().unwrap().clear();
        p.innesta("archivi.spazio_libero", 10u64);
        let v = giro(&|_, _| {});
        assert!(v[0].rimandato && v[0].perche.is_some() && tenuti().unwrap().len() == 1, "poco spazio: si riprova, e si dice");
        p.togli_innesto("archivi.spazio_libero");
        // tenuti aperti da un altro programma: tre giri, poi ci si accontenta
        let f = std::fs::File::options().read(true).write(true).open(g.cartella.join("altro.pak")).unwrap();
        for _ in 0..TENTATIVI {
            assert_eq!(quanti(), 1);
            giro(&|_, _| {});
        }
        assert_eq!((quanti(), tenuti().unwrap().len()), (0, 1));
        drop(f);
        // tolta la spunta dopo lo sguardo: non si tocca
        let nuovo = p.file_byte("Steam/steamapps/common/Alfa/nuovo.pak", &righe(9000));
        assert_eq!(quanti(), 0);
        let pronti = pronti().unwrap().giochi;
        tieni(&g, false).unwrap();
        assert!(pronti.len() == 1 && comprimi(&pronti, &Ferma::nuovo(), &|_, _| {}).unwrap().is_empty() && nuovo.exists());
        // disinstallato: esce da solo
        tieni(&g, true).unwrap();
        std::fs::remove_file(p.d.join("Steam/steamapps/appmanifest_9999940.acf")).unwrap();
        // ma non se manca il disco dov'era Steam
        let reg = Arc::new(Finto::default());
        let vuoto = ('D'..='Z').map(|c| format!("{c}:/")).find(|r| !Path::new(r).is_dir()).unwrap();
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &format!("{vuoto}Steam"))]);
        let come: Arc<dyn Registro> = reg.clone();
        p.innesta("giochi.registro", come);
        assert!(quanti() == 0 && tenuti().unwrap().len() == 1);
        reg.testi(Ramo::Utente, r"Software\Valve\Steam", &[("SteamPath", &p.d.join("Steam").display().to_string())]);
        assert!(quanti() == 0 && tenuti().unwrap().is_empty());
    }
}
