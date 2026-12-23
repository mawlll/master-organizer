// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Aggiornamento automatico dei programmi in una lista a parte: ogni 24 ore o ogni 7 giorni
//! (a programma aperto, anche nell'area di notifica) si cerca se i programmi della lista hanno una
//! versione nuova e si aggiornano da soli, uno alla volta, senza finestre. Solo winget e Homebrew:
//! gli altri gestori vogliono una password a ogni giro. Quello che non e' in lista non si tocca.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::coda::{self, Passo, Stati};
use super::Aggiornamento;
use crate::base::{Errore, Esito, Ferma};
use crate::lingua::{t, tf};
use crate::impostazioni;

const CHIAVE: &str = "aggiornamento_auto";
const CHIAVE_ULTIMO: &str = "aggiornamento_auto_ultimo";
const CHIAVE_ESITO: &str = "aggiornamento_auto_esito";
/// Qualche programma chiedeva i permessi di amministratore e il giro non li aveva.
const CHIAVE_PERMESSI: &str = "aggiornamento_auto_permessi";
/// Le due scelte di ritmo: ogni giorno o ogni settimana.
pub const RITMI: [u32; 2] = [1, 7];
/// Tetto alla lista: nessuno ne ha tante, e una lista enorme sarebbe un file rovinato.
pub const MASSIMO: usize = 300;

/// Un programma in lista.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voce {
    pub id: String,
    pub nome: String,
}

/// La lista e il ritmo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impostazione {
    /// ogni quanti giorni: 1 o 7
    pub giorni: u32,
    pub voci: Vec<Voce>,
}

impl Default for Impostazione {
    fn default() -> Self {
        Impostazione { giorni: 1, voci: Vec::new() }
    }
}

impl Impostazione {
    /// Un file rovinato o scritto a mano non porta ritmi strani o id pericolosi.
    fn pulita(mut self) -> Self {
        if !RITMI.contains(&self.giorni) {
            self.giorni = 1;
        }
        let mut visti = std::collections::HashSet::new();
        self.voci.retain(|v| coda::id_sicuro(&v.id) && visti.insert(v.id.to_lowercase()));
        self.voci.truncate(MASSIMO);
        for v in &mut self.voci {
            v.nome = v.nome.chars().filter(|c| !c.is_control()).take(120).collect();
        }
        self
    }
}

pub fn carica() -> Impostazione {
    impostazioni::leggi().get(CHIAVE).and_then(|v| serde_json::from_value::<Impostazione>(v.clone()).ok()).unwrap_or_default().pulita()
}

pub fn salva(i: &Impostazione) -> Esito<()> {
    impostazioni::metti(CHIAVE, json!(i.clone().pulita()))
}

/// Mette in lista questi programmi (gli id gia' presenti restano); torna quanti sono nuovi.
pub fn aggiungi(nuove: &[Voce]) -> Esito<usize> {
    let mut i = carica();
    let prima = i.voci.len();
    for v in nuove {
        if !i.voci.iter().any(|x| x.id.eq_ignore_ascii_case(&v.id)) {
            i.voci.push(v.clone());
        }
    }
    let i = i.pulita();
    let nuovi = i.voci.len().saturating_sub(prima);
    salva(&i)?;
    Ok(nuovi)
}

/// Toglie un programma dalla lista.
pub fn togli(id: &str) -> Esito<()> {
    let mut i = carica();
    i.voci.retain(|v| v.id != id);
    salva(&i)
}

fn adesso() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs()
}

/// L'ultimo giro (secondi dal 1970), 0 = mai.
pub fn ultimo() -> u64 {
    impostazioni::leggi().get(CHIAVE_ULTIMO).and_then(Value::as_u64).unwrap_or(0)
}

/// Com'e' andato l'ultimo giro, in una riga.
pub fn ultimo_esito() -> String {
    impostazioni::leggi().get(CHIAVE_ESITO).and_then(Value::as_str).unwrap_or("").to_string()
}

/// E' ora del giro? Passato il ritmo dall'ultimo (o l'orologio e' tornato indietro) e c'e' qualcosa in lista.
pub fn e_ora(i: &Impostazione, ultimo: u64, adesso: u64) -> bool {
    !i.voci.is_empty() && (adesso >= ultimo.saturating_add(u64::from(i.giorni) * 86_400) || adesso < ultimo)
}

/// Con i permessi di amministratore si rifa' subito, una volta, il giro a cui mancavano (partito col
/// computer, il programma non li ha).
pub fn da_fare() -> bool {
    let i = carica();
    e_ora(&i, ultimo(), adesso()) || da_rifare(&i, crate::admin::e_admin())
}

fn da_rifare(i: &Impostazione, admin: bool) -> bool {
    admin && !i.voci.is_empty() && mancavano_permessi()
}

fn mancavano_permessi() -> bool {
    impostazioni::leggi().get(CHIAVE_PERMESSI).and_then(Value::as_bool).unwrap_or(false)
}

/// Com'e' andato un giro.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Riepilogo {
    pub aggiornati: Vec<String>,
    /// non riusciti per mancanza dei permessi di amministratore
    pub servono_permessi: Vec<String>,
    /// non riusciti per un altro motivo: (id, codice)
    pub falliti: Vec<(String, i32)>,
    /// quanti della lista non avevano aggiornamenti
    pub gia_a_posto: usize,
    pub fermato: bool,
}

impl Riepilogo {
    pub fn testo(&self) -> String {
        let mut p = Vec::new();
        if !self.aggiornati.is_empty() {
            p.push(tf("Aggiornati {0}: {1}.", &[&self.aggiornati.len(), &self.aggiornati.join(", ")]));
        }
        if !self.servono_permessi.is_empty() {
            p.push(tf(
                "{0} servono i permessi di amministratore: {1}.",
                &[&self.servono_permessi.len(), &self.servono_permessi.join(", ")],
            ));
        }
        if !self.falliti.is_empty() {
            let elenco: Vec<String> = self.falliti.iter().map(|(i, c)| match coda::motivo(*c) {
                Some((breve, _)) => format!("{i} ({})", t(breve)),
                None => format!("{i} ({c})"),
            }).collect();
            p.push(tf("Non riusciti {0}: {1}.", &[&self.falliti.len(), &elenco.join(", ")]));
        }
        if self.fermato {
            p.push(t("Fermato prima della fine."));
        }
        if p.is_empty() {
            return t("Tutto aggiornato.");
        }
        p.join(" ")
    }

    /// C'e' qualcosa da dire a chi usa il programma? (niente notifica se e' tutto a posto)
    pub fn da_dire(&self) -> bool {
        !self.aggiornati.is_empty() || !self.servono_permessi.is_empty() || !self.falliti.is_empty()
    }
}

/// Il lavoro vero: fra gli aggiornamenti `disponibili` prende quelli in lista e li esegue.
pub fn aggiorna_i_in_lista(
    fam: &str,
    voci: &[Voce],
    disponibili: &[Aggiornamento],
    ferma: &Ferma,
    avanza: &dyn Fn(usize, usize),
) -> Riepilogo {
    let da_fare: Vec<&Voce> = voci
        .iter()
        .filter(|v| disponibili.iter().any(|(_, id, _, _)| id.eq_ignore_ascii_case(&v.id)))
        .collect();
    let mut r = Riepilogo { gia_a_posto: voci.len().saturating_sub(da_fare.len()), ..Riepilogo::default() };
    if da_fare.is_empty() {
        return r;
    }
    // l'id esatto che winget ha scritto, non quello scritto da noi (le maiuscole possono differire)
    let ids: Vec<String> = da_fare
        .iter()
        .filter_map(|v| disponibili.iter().find(|(_, id, _, _)| id.eq_ignore_ascii_case(&v.id)).map(|(_, id, _, _)| id.clone()))
        .collect();
    let stati: Stati = Arc::new(Mutex::new(HashMap::new()));
    let elementi = coda::elementi_per(fam, &ids);
    coda::esegui(&elementi, &stati, &|| ferma.richiesto(), avanza, &|| {});
    let stati = stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for id in &ids {
        let nome = da_fare.iter().find(|v| v.id.eq_ignore_ascii_case(id)).map_or_else(|| id.clone(), |v| v.nome.clone());
        let nome = if nome.is_empty() { id.clone() } else { nome };
        match stati.get(id) {
            Some(Passo::Fatto) => r.aggiornati.push(nome),
            // winget caduto: non si sa se e' andato. Va tra i falliti col suo motivo, il giro dopo rilegge
            Some(Passo::Fallito(c)) if coda::caduto(*c) => r.falliti.push((nome, *c)),
            Some(Passo::Fallito(c)) if coda::serve_admin(*c) => r.servono_permessi.push(nome),
            Some(Passo::Fallito(c)) => r.falliti.push((nome, *c)),
            _ => r.fermato = true,
        }
    }
    r
}

/// Il giro: segna la data (anche se qualcosa va storto, per non riprovare ogni minuto), legge cosa
/// e' disponibile e aggiorna quelli in lista. Due copie del programma insieme: lo fa una sola.
pub fn giro(fam: &str, ferma: &Ferma, avanza: &dyn Fn(usize, usize)) -> Esito<Riepilogo> {
    if !matches!(fam, "winget" | "brew") {
        return Err(Errore::valore(t("Questo sistema non si aggiorna da solo.")));
    }
    let cartella = crate::ambiente::cartella_dati();
    std::fs::create_dir_all(&cartella)?;
    let blocco = std::fs::File::options().create(true).truncate(false).write(true).open(cartella.join("autoaggiorna.lock"))?;
    if blocco.try_lock().is_err() {
        // un altro giro e' in corso: non e' «tutto aggiornato», il giro non e' partito
        return Ok(Riepilogo { fermato: true, ..Riepilogo::default() });
    }
    impostazioni::metti(CHIAVE_ULTIMO, json!(adesso()))?;
    if crate::admin::e_admin() && mancavano_permessi() {
        impostazioni::metti(CHIAVE_PERMESSI, json!(false))?; // prima del giro: rifatto una volta sola
    }
    let voci = carica().voci;
    let r = if voci.is_empty() {
        Riepilogo::default()
    } else {
        let disponibili = super::disponibili(fam)?;
        aggiorna_i_in_lista(fam, &voci, &disponibili, ferma, avanza)
    };
    let _ = impostazioni::metti(CHIAVE_ESITO, json!(r.testo()));
    if !r.servono_permessi.is_empty() && !crate::admin::e_admin() {
        let _ = impostazioni::metti(CHIAVE_PERMESSI, json!(true));
    }
    Ok(r)
}

#[cfg(test)]
mod prove {
    use super::*;
    use crate::prova::Prova;

    fn voce(id: &str) -> Voce {
        Voce { id: id.into(), nome: id.into() }
    }

    #[test]
    fn e_ora_dopo_il_ritmo_e_solo_con_qualcosa_in_lista() {
        let vuota = Impostazione::default();
        assert!(!e_ora(&vuota, 0, 10_000_000));
        let mut i = Impostazione { giorni: 1, voci: vec![voce("A.B")] };
        assert!(e_ora(&i, 0, 10_000_000), "mai fatto");
        assert!(!e_ora(&i, 1_000_000, 1_000_000 + 86_399));
        assert!(e_ora(&i, 1_000_000, 1_000_000 + 86_400));
        i.giorni = 7;
        assert!(!e_ora(&i, 1_000_000, 1_000_000 + 6 * 86_400));
        assert!(e_ora(&i, 1_000_000, 1_000_000 + 7 * 86_400));
        assert!(e_ora(&i, 1_000_000, 500_000), "orologio tornato indietro");
    }

    #[test]
    fn la_lista_si_pulisce_e_si_salva() {
        let _p = Prova::nuova();
        assert_eq!(carica(), Impostazione::default());
        assert_eq!(aggiungi(&[voce("Git.Git"), voce("git.git"), voce("7zip.7zip"), voce("cattivo; rm")]).unwrap(), 2);
        assert_eq!(aggiungi(&[voce("Git.Git")]).unwrap(), 0);
        let mut i = carica();
        assert_eq!(i.voci.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["Git.Git", "7zip.7zip"]);
        i.giorni = 99;
        salva(&i).unwrap();
        assert_eq!(carica().giorni, 1, "ritmo strano = ogni giorno");
        togli("Git.Git").unwrap();
        assert_eq!(carica().voci.len(), 1);
    }

    #[test]
    fn il_giro_aggiorna_solo_chi_e_in_lista_e_dice_com_e_andata() {
        use std::sync::{Arc, Mutex};
        let p = Prova::nuova();
        let visti: Arc<Mutex<Vec<String>>> = Arc::default();
        let v = visti.clone();
        // Git chiede i permessi, 7-Zip va, Altro non e' in lista
        let finto: coda::Finto = Arc::new(move |cmd, _| {
            v.lock().unwrap().push(cmd[3].clone());
            Ok(match cmd[3].as_str() {
                "Git.Git" => 0x8A15_0006u32.cast_signed(),
                "Strano.Programma" => 5,
                _ => 0,
            })
        });
        p.innesta("aggiorna.coda", finto);
        let voci = vec![voce("7zip.7zip"), voce("Git.Git"), voce("Strano.Programma"), voce("Gia.Aggiornato")];
        let dispon: Vec<Aggiornamento> = ["7zip.7zip", "Git.Git", "Strano.Programma", "Altro.Programma"]
            .iter()
            .map(|i| ((*i).to_string(), (*i).to_string(), "1".to_string(), "2".to_string()))
            .collect();
        let r = aggiorna_i_in_lista("winget", &voci, &dispon, &Ferma::default(), &|_, _| {});
        assert_eq!(*visti.lock().unwrap(), ["7zip.7zip", "Git.Git", "Strano.Programma"], "Altro.Programma non si tocca");
        assert_eq!(r.aggiornati, ["7zip.7zip"]);
        assert_eq!(r.servono_permessi, ["Git.Git"]);
        assert_eq!(r.falliti, [("Strano.Programma".to_string(), 5)]);
        assert_eq!(r.gia_a_posto, 1);
        assert!(r.da_dire());
        assert!(Riepilogo::default().testo().contains(&t("Tutto aggiornato.")));
        assert!(!Riepilogo::default().da_dire());
    }

    #[test]
    fn il_giro_non_parte_su_un_sistema_che_chiede_la_password() {
        let _p = Prova::nuova();
        assert!(giro("apt", &Ferma::default(), &|_, _| {}).is_err());
    }

    /// Mancavano i permessi: la prima volta che ci sono il giro si rifa' subito, una volta sola.
    #[test]
    fn coi_permessi_si_rifa_quello_che_non_era_riuscito() {
        let _p = Prova::nuova();
        impostazioni::metti(CHIAVE_ULTIMO, json!(adesso())).unwrap();
        assert!(!mancavano_permessi() && !da_rifare(&carica(), true), "niente in lista, niente da rifare");
        aggiungi(&[voce("Git.Git")]).unwrap();
        impostazioni::metti(CHIAVE_PERMESSI, json!(true)).unwrap();
        assert!(da_rifare(&carica(), true) && !da_rifare(&carica(), false));
        impostazioni::metti(CHIAVE_PERMESSI, json!(false)).unwrap();
        assert!(!da_rifare(&carica(), true));
    }
}
