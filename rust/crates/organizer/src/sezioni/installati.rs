// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Programmi installati: tutti i programmi del computer, con la versione nuova quando c'e',
//! l'aggiornamento in un clic (gli spuntati o tutti) e la disinstallazione degli spuntati.
//! Windows con winget (senza finestre: un programma alla volta, con la sua barra), Linux con apt
//! o pacman (permessi da pkexec), macOS con Homebrew. La disinstallazione con winget resta nella
//! finestra nera: li' servono le domande dei programmi. Con apt, prima di disinstallare si mostra TUTTO quello che se ne andrebbe.

use std::collections::{HashMap, HashSet};

use egui::{RichText, Ui};
use organizer_core::aggiorna::automatico;
use organizer_core::aggiorna::coda::{self, Elemento, Passo, Stati};
use organizer_core::aggiorna::urgenza::{self, Urgenza};
use organizer_core::aggiorna::{self, installati::Installato};
use organizer_core::lingua::segna;
use organizer_core::{ambiente, pacchetti_linux as pl, processo, t, tf};

use crate::campi::Campi;
use crate::scheda::{Finestra, Scheda};
use crate::tabella::{Come, Tabella, Tag};

pub struct Installati {
    pub campi: Campi,
    pub tab: Tabella<String>,
    /// winget, apt, pacman o brew; `None` = sistema non supportato.
    pub fam: Option<&'static str>,
    /// Tutto l'elenco letto; la tabella ne mostra la parte che passa il filtro.
    pub voci: Vec<Installato>,
    /// Il filtro con cui e' stata riempita la tabella (cerca, solo con aggiornamenti).
    filtro: (String, bool),
    /// Gli id spuntati, anche quelli che il filtro adesso nasconde.
    spuntati: HashSet<String>,
    /// gli id nella lista degli aggiornamenti automatici: spunta verde
    pub automatici: HashSet<String>,
    caricato: bool,
    /// gli aggiornamenti da colorare (id -> perche')
    pub urgenze: HashMap<String, Urgenza>,
    /// a che punto e' l'aggiornamento di ogni programma
    pub stati: Stati,
    /// com'e' andato l'ultimo aggiornamento: detto insieme all'elenco riletto
    riepilogo: Option<String>,
    /// dopo una coda: gli id aggiornati con «tutto», da controllare sull'elenco riletto
    da_riepilogare: Option<Vec<String>>,
}

impl Default for Installati {
    fn default() -> Self {
        Self::con(if ambiente::windows() { Some("winget") } else { pl::famiglia(None) })
    }
}

impl Installati {
    pub fn con(fam: Option<&'static str>) -> Self {
        let campi = Campi::nuovi()
            .con_testo("cerca", "")
            .con_spunta("solo_nuovi", false)
            .non_ricordare(&["cerca"])
            .fuori_firma(&["cerca", "solo_nuovi"]);
        let tab = Tabella::new(&["programma", "id", "versione", "disponibile"], &[300.0, 320.0, 130.0, 130.0]);
        Installati {
            campi,
            tab,
            fam,
            voci: Vec::new(),
            filtro: (String::new(), false),
            spuntati: HashSet::new(),
            automatici: HashSet::new(),
            caricato: false,
            urgenze: HashMap::new(),
            stati: Stati::default(),
            riepilogo: None,
            da_riepilogare: None,
        }
    }

    /// Dopo un'azione confermata le spunte si tolgono: mai ritrovarle nella domanda dopo
    /// (aggiornati A e B, poi «Disinstalla» per C avrebbe compreso anche A e B).
    fn togli_spunte(&mut self) {
        self.spuntati.clear();
        for r in &mut self.tab.righe {
            r.attivo = false;
        }
    }

    fn filtro_ora(&self) -> (String, bool) {
        (self.campi.testo("cerca").trim().to_lowercase(), self.campi.spunta("solo_nuovi"))
    }

    /// Rimette in tabella le voci che passano il filtro; le spunte restano.
    pub fn riempi(&mut self) {
        // le righe visibili dicono com'e' adesso la loro spunta; quelle nascoste restano com'erano
        for r in &self.tab.righe {
            if r.attivo {
                self.spuntati.insert(r.ogg.clone());
            } else {
                self.spuntati.remove(&r.ogg);
            }
        }
        let spuntati = &self.spuntati;
        self.filtro = self.filtro_ora();
        let (cerca, solo_nuovi) = self.filtro.clone();
        self.tab.svuota_tenendo_firma();
        for v in &self.voci {
            let passa = (cerca.is_empty()
                || v.nome.to_lowercase().contains(&cerca)
                || v.id.to_lowercase().contains(&cerca))
                && (!solo_nuovi || v.nuova.is_some());
            if !passa {
                continue;
            }
            let come = if v.aggiornabile || v.rimovibile {
                let c = Come::default().attivo(spuntati.contains(&v.id));
                // la versione nuova c'e' ma l'id non e' sicuro sulla riga di comando: solo «Aggiorna tutto»
                if v.nuova.is_some() && !v.aggiornabile { c.tag(Tag::Problema) } else { c }
            } else if v.nuova.is_some() {
                // la versione nuova c'e' ma l'id non e' sicuro sulla riga di comando: solo «Aggiorna tutto»
                Come::default().bloccato(true).tag(Tag::Problema)
            } else {
                Come::default().bloccato(true).tag(Tag::Spento)
            };
            let valori = vec![v.nome.clone(), v.id.clone(), v.versione.clone(), v.nuova.clone().unwrap_or_default()];
            self.tab.aggiungi(v.id.clone(), valori, come);
        }
        self.tab.metti_firma(self.campi.firma());
    }

    /// Rilegge la lista degli aggiornamenti automatici (cambia anche dalla sua sezione).
    fn leggi_automatici(&mut self) {
        self.automatici = automatico::carica().voci.into_iter().map(|v| v.id).collect();
    }

    fn da_aggiornare(&self) -> usize {
        self.voci.iter().filter(|v| v.nuova.is_some()).count()
    }

    /// «Controlla aggiornamenti»: rilegge i programmi installati.
    pub fn carica(&mut self, f: &mut Finestra) {
        self.caricato = true;
        let Some(fam) = self.fam else {
            f.stato(if ambiente::mac() {
                t("Serve Homebrew (brew.sh).")
            } else {
                t("Sistema non supportato: servono apt, dnf, zypper o pacman.")
            });
            return;
        };
        f.in_fondo::<Installati, (Vec<Installato>, HashMap<String, Urgenza>)>(
            &t("Ricerca aggiornamenti"),
            false,
            move |_, _| {
                let voci = aggiorna::installati::installati(fam)?;
                let da_valutare: Vec<urgenza::Voce> = voci
                    .iter()
                    .filter_map(|v| {
                        let nuova = v.nuova.clone()?;
                        Some(urgenza::Voce { nome: v.nome.clone(), id: v.id.clone(), versione: v.versione.clone(), nuova })
                    })
                    .collect();
                let urgenze = urgenza::valuta(fam, &da_valutare);
                Ok((voci, urgenze))
            },
            |s, (voci, urgenze), f| {
                s.voci = voci;
                s.urgenze = urgenze;
                s.riempi();
                s.riepiloga();
                let elenco = tf("{0} programmi installati, {1} da aggiornare.", &[&s.voci.len(), &s.da_aggiornare()]);
                f.stato(match s.riepilogo.take() {
                    Some(r) => format!("{r} {elenco}"),
                    None => elenco,
                });
            },
        );
    }

    /// Il conto dell'ultima coda. «Tutto» risponde bene anche se salta qualcosa: chi risulta
    /// ancora da aggiornare non si segna come fatto.
    fn riepiloga(&mut self) {
        let Some(dubbi) = self.da_riepilogare.take() else { return };
        let (mut fatti, tutti) = coda::conta(&self.stati);
        let mut falliti = 0usize;
        let mut admin = 0usize;
        {
            let mut stati = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // il gestore si e' chiuso da solo a installazione fatta (winget 1.30, 19/12/2026), o dice
            // «nessun aggiornamento adatto»: se l'elenco riletto non propone piu' l'aggiornamento, il
            // programma e' aggiornato. Se lo propone ancora non e' stato fatto niente (WinRAR, 22/12/2026)
            for (id, passo) in stati.iter_mut() {
                let Passo::Fallito(c) = *passo else { continue };
                if (coda::caduto(c) || c == coda::GIA_AGGIORNATO) && !self.voci.iter().any(|v| &v.id == id && v.nuova.is_some()) {
                    *passo = Passo::Fatto;
                    fatti += 1;
                } else if coda::serve_admin(c) && !organizer_core::admin::e_admin() {
                    admin += 1;
                } else {
                    falliti += 1;
                }
            }
            for id in dubbi {
                let ancora = self.voci.iter().any(|v| v.id == id && v.nuova.is_some());
                if ancora && stati.get(&id) == Some(&Passo::Fatto) {
                    stati.remove(&id);
                    fatti = fatti.saturating_sub(1);
                }
            }
        }
        let mut testo = tf("Aggiornati {0} su {1}.", &[&fatti, &tutti]);
        if admin > 0 {
            testo.push(' ');
            testo.push_str(&tf("{0} servono i permessi di amministratore: premi «Riprova come amministratore».", &[&admin]));
        }
        if falliti > 0 {
            testo.push(' ');
            testo.push_str(&tf("{0} non riusciti: il perché è nella colonna «disponibile».", &[&falliti]));
        }
        self.riepilogo = Some(testo);
    }

    /// «Aggiorna gli spuntati».
    pub fn aggiorna_spuntati(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let Some(ids) = self.spuntati_che(f, |v| v.aggiornabile) else { return };
        if ids.is_empty() {
            f.avviso(&t("Programmi installati"), t("Nessuno degli spuntati ha un aggiornamento."));
            return;
        }
        let domanda = aggiorna::domanda_sistema_intero(fam).unwrap_or_else(|| tf("Aggiornare {0} programmi?", &[&ids.len()]));
        match fam {
            "winget" | "brew" => self.in_coda(f, domanda, elementi(fam, &ids)),
            _ => {
                let cmd = aggiorna::comando(fam, &ids, None);
                self.lancia(f, fam, domanda, cmd, false, ids);
            }
        }
    }

    /// Chiede, poi aggiorna senza finestre un programma alla volta; «Ferma» interrompe.
    fn in_coda(&mut self, f: &mut Finestra, domanda: String, elementi: Vec<Elemento>) {
        f.chiedi::<Installati>(&t("Programmi installati"), domanda, move |s, f| {
            s.pulisci_stati();
            s.togli_spunte();
            let stati = s.stati.clone();
            let ctx = f.ctx().clone();
            // un comando che non nomina i suoi id e' un «aggiorna tutto»
            let dubbi: Vec<String> = elementi
                .iter()
                .filter(|e| !e.ids.iter().any(|id| e.comando.contains(id)))
                .flat_map(|e| e.ids.clone())
                .collect();
            f.in_fondo::<Installati, Option<(i32, String)>>(
                &t("Aggiornamento"),
                true,
                move |ferma, av| {
                    Ok(coda::esegui(&elementi, &stati, &|| ferma.richiesto(), &|i, n| av.av(i, n), &|| ctx.request_repaint()))
                },
                move |s, errori, f| {
                    // si sta chiudendo: niente nuova ricerca
                    if f.chiusura_confermata() {
                        return;
                    }
                    if errori.as_ref().is_some_and(|(c, _)| coda::serve_admin(*c)) && !organizer_core::admin::e_admin() {
                        f.avviso(
                            &t("Programmi installati"),
                            t("Serve il permesso di amministratore: premi «Riprova come amministratore»."),
                        );
                    } else if let Some((codice, coda)) = errori {
                        f.attenzione(
                            &t("Programmi installati"),
                            tf("Aggiornamento non riuscito (codice {0}).\n\n{1}", &[&codice, &coda]),
                        );
                    }
                    s.da_riepilogare = Some(dubbi);
                    s.carica(f);
                },
            );
        });
    }

    /// Gli id non riusciti che con i permessi di amministratore possono andare.
    pub fn da_riprovare(&self) -> Vec<String> {
        let stati = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ids: Vec<String> = stati
            .iter()
            .filter(|(id, p)| matches!(p, Passo::Fallito(c) if coda::da_riprovare_con_permesso(*c)) && coda::id_sicuro(id) && self.voci.iter().any(|v| &v.id == *id && v.aggiornabile))
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// «Riprova come amministratore»: Windows chiede il consenso una volta, poi winget aggiorna
    /// con i permessi i programmi che senza non ci sono riusciti.
    pub fn riprova_con_permesso(&mut self, f: &mut Finestra) {
        let ids = self.da_riprovare();
        if ids.is_empty() {
            return;
        }
        let nomi: Vec<String> = ids.iter().map(|id| self.voci.iter().find(|v| &v.id == id).map_or_else(|| id.clone(), |v| v.nome.clone())).collect();
        let domanda = tf("Riprovare {0} programmi con i permessi di amministratore? Windows chiede il consenso.", &[&ids.len()]) + "\n\n" + &elenco_breve(&nomi);
        f.chiedi::<Installati>(&t("Programmi installati"), domanda, move |s, f| {
            s.metti_stati(&ids, Passo::Aggiorno(None));
            let chiesti = ids.clone();
            f.in_fondo::<Installati, HashMap<String, i32>>(
                &t("Aggiornamento"),
                false,
                move |_, _| Ok(coda::con_permesso(&chiesti)?),
                move |s, codici, f| {
                    if codici.is_empty() {
                        // consenso non dato: tutto resta com'era
                        s.metti_stati(&ids, Passo::Fallito(0x8A15_0019u32.cast_signed()));
                        f.avviso(&t("Programmi installati"), t("Permesso di amministratore non dato: niente aggiornato."));
                        return;
                    }
                    for id in &ids {
                        let passo = match codici.get(id) {
                            Some(0) => Passo::Fatto,
                            Some(c) => Passo::Fallito(*c),
                            None => Passo::Fallito(1),
                        };
                        s.metti_stati(std::slice::from_ref(id), passo);
                    }
                    s.da_riepilogare = Some(Vec::new());
                    s.carica(f);
                },
            );
        });
    }

    fn pulisci_stati(&self) {
        self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    fn metti_stati(&self, ids: &[String], passo: Passo) {
        let mut s = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for id in ids {
            s.insert(id.clone(), passo);
        }
    }

    /// Gli id spuntati e visibili che passano `tiene` (quello che si vede e' quello che si fa);
    /// `None`, con l'avviso gia' dato, se non c'e' niente di spuntato.
    fn spuntati_che(&self, f: &mut Finestra, tiene: impl Fn(&Installato) -> bool) -> Option<Vec<String>> {
        let firma = self.campi.firma();
        let scelti: Vec<String> = self.tab.scelti(f, &firma).into_iter().cloned().collect();
        if scelti.is_empty() {
            // spunte c'erano ma le opzioni sono cambiate: l'avviso l'ha gia' dato la tabella
            if !self.tab.righe.iter().any(|r| r.attivo) {
                f.avviso(&t("Programmi installati"), t("Niente di spuntato."));
            }
            return None;
        }
        let mut ids: Vec<String> =
            scelti.into_iter().filter(|id| self.voci.iter().any(|v| &v.id == id && tiene(v))).collect();
        ids.sort();
        ids.dedup();
        Some(ids)
    }

    /// «Metti nell'aggiornamento automatico»: gli spuntati vanno nella lista a parte.
    pub fn metti_in_automatico(&mut self, f: &mut Finestra) {
        let Some(ids) = self.spuntati_che(f, |v| v.aggiornabile || v.rimovibile) else { return };
        if ids.is_empty() {
            f.avviso(&t("Programmi installati"), t("Di questi programmi non si può aggiornare l'id da qui."));
            return;
        }
        let voci: Vec<automatico::Voce> = ids
            .iter()
            .map(|id| automatico::Voce { id: id.clone(), nome: self.voci.iter().find(|v| &v.id == id).map(|v| v.nome.clone()).unwrap_or_default() })
            .collect();
        match automatico::aggiungi(&voci) {
            Ok(n) => {
                self.leggi_automatici();
                f.all_app(crate::scheda::Richiesta::RileggiAutomatici);
                f.stato(tf("{0} programmi nella lista degli aggiornamenti automatici.", &[&n]));
                // la lista sta in una sezione a parte: ci si va subito, cosi' si vede
                f.all_app(crate::scheda::Richiesta::Vai("Aggiornamenti automatici".to_string()));
            }
            Err(e) => f.mostra_errore(&t("Programmi installati"), e),
        }
    }

    /// «Disinstalla gli spuntati»: chiede mostrando l'elenco (con apt: anche quello che apt
    /// toglierebbe in piu'), poi disinstalla e rilegge l'elenco.
    pub fn disinstalla_spuntati(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let Some(ids) = self.spuntati_che(f, |v| v.rimovibile) else { return };
        if ids.is_empty() {
            f.avviso(&t("Programmi installati"), t("Nessuno degli spuntati si può disinstallare da qui."));
            return;
        }
        let nomi: Vec<String> = ids
            .iter()
            .map(|id| self.voci.iter().find(|v| &v.id == id).map_or_else(|| id.clone(), |v| v.nome.clone()))
            .collect();
        if fam != "apt" {
            let mut domanda = tf("Disinstallare {0} programmi?", &[&ids.len()]) + "\n\n" + &elenco_breve(&nomi);
            if fam == "winget" {
                domanda.push_str("\n\n");
                domanda.push_str(&t("Si apre la finestra nera: alcuni programmi fanno le loro domande."));
            }
            let cmd = aggiorna::installati::comando_rimuovi(fam, &ids, None);
            self.lancia(f, fam, domanda, cmd, true, Vec::new());
            return;
        }
        // apt: prima la prova a vuoto, per dire TUTTO quello che se ne va
        let ids2 = ids.clone();
        f.in_fondo::<Installati, Vec<String>>(
            &t("Controllo dipendenze"),
            false,
            move |_, _| aggiorna::installati::anteprima_rimozione("apt", &ids2),
            move |s, via, f| {
                let extra: Vec<String> = via.iter().filter(|p| !ids.contains(p)).cloned().collect();
                let mut domanda = tf("Disinstallare {0} programmi?", &[&ids.len()]) + "\n\n" + &elenco_breve(&nomi);
                if !extra.is_empty() {
                    domanda.push_str("\n\n");
                    domanda.push_str(&tf(
                        "ATTENZIONE: apt toglie anche {0} pacchetti che ne hanno bisogno:",
                        &[&extra.len()],
                    ));
                    domanda.push('\n');
                    domanda.push_str(&elenco_breve(&extra));
                }
                let cmd = aggiorna::installati::comando_rimuovi("apt", &ids, None);
                s.lancia(f, "apt", domanda, cmd, true, Vec::new());
            },
        );
    }

    /// «Aggiorna tutto»: tutto quello che ha una versione nuova, in un clic.
    pub fn aggiorna_tutto(&mut self, f: &mut Finestra) {
        let Some(fam) = self.fam else {
            f.avviso(&t("Programmi installati"), t("Sistema non supportato."));
            return;
        };
        let n = self.da_aggiornare();
        if n == 0 {
            f.avviso(&t("Programmi installati"), t("Nessun aggiornamento disponibile."));
            return;
        }
        let domanda = aggiorna::domanda_sistema_intero(fam).unwrap_or_else(|| tf("Aggiornare {0} programmi?", &[&n]));
        let tutti: Vec<String> = self.voci.iter().filter(|v| v.nuova.is_some()).map(|v| v.id.clone()).collect();
        if matches!(fam, "winget" | "brew") {
            let si: Vec<String> = self.voci.iter().filter(|v| v.aggiornabile).map(|v| v.id.clone()).collect();
            let resto: Vec<String> = tutti.into_iter().filter(|id| !si.contains(id)).collect();
            let mut coda = elementi(fam, &si);
            if !resto.is_empty() {
                // id che l'elenco non ha letto interi: li aggiorna il gestore con «tutto»
                let comando = if fam == "winget" {
                    coda::comando_winget_tutto()
                } else {
                    vec![pl::brew().unwrap_or_else(|| "brew".to_string()), "upgrade".to_string()]
                };
                coda.push(Elemento { ids: resto, comando });
            }
            self.in_coda(f, domanda, coda);
            return;
        }
        let cmd = aggiorna::installati::comando_tutto(fam, None);
        self.lancia(f, fam, domanda, cmd, false, tutti);
    }

    /// Chiede, poi aggiorna (o disinstalla, con `via`) col gestore del sistema, qui (la password
    /// la chiede pkexec), e alla fine rilegge l'elenco. Con winget serve solo per disinstallare,
    /// nella finestra nera. `righe` = gli id che mostrano la barra mentre si aggiorna.
    fn lancia(
        &mut self,
        f: &mut Finestra,
        fam: &'static str,
        domanda: String,
        cmd: organizer_core::Esito<Vec<String>>,
        via: bool,
        righe: Vec<String>,
    ) {
        let titolo = t("Programmi installati");
        let cmd = match cmd {
            Ok(c) => c,
            Err(e) => {
                f.mostra_errore(&titolo, e);
                return;
            }
        };
        if cmd.first().is_some_and(|c| c == "pkexec") && pl::manca_pkexec() {
            f.attenzione(&titolo, t("Manca pkexec (pacchetto polkit / pkexec): serve per i permessi."));
            return;
        }
        let irreversibile = via;
        f.chiedi::<Installati>(&titolo, domanda, move |s, f| {
            s.togli_spunte();
            if fam == "winget" {
                match processo::avvia_in_console(&cmd) {
                    Ok(()) => f.stato(t("Disinstallazione avviata nella finestra nera.")),
                    Err(e) => f.mostra_errore(&t("Programmi installati"), organizer_core::Errore::Io(e)),
                }
                return;
            }
            s.pulisci_stati();
            s.metti_stati(&righe, Passo::Aggiorno(None));
            f.in_fondo::<Installati, (i32, String)>(
                &if via { t("Disinstallazione") } else { t("Aggiornamento") },
                false,
                move |_, _| Ok(super::programmi::esegui(&cmd)),
                move |s, (codice, coda), f| {
                    let titolo = t("Programmi installati");
                    s.metti_stati(
                        &righe,
                        match codice {
                            0 => Passo::Fatto,
                            126 | 127 => Passo::Fermato,
                            c => Passo::Fallito(c),
                        },
                    );
                    if codice == 126 || codice == 127 {
                        let testo = if via {
                            t("Password non data: niente disinstallato.")
                        } else {
                            t("Password non data: niente aggiornato.")
                        };
                        f.avviso(&titolo, testo);
                    } else if codice != 0 && coda::serve_admin(codice) && !organizer_core::admin::e_admin() {
                        f.avviso(&titolo, t("Serve il permesso di amministratore: premi «Riprova come amministratore»."));
                    } else if codice != 0 && via {
                        f.attenzione(&titolo, tf("Disinstallazione non riuscita (codice {0}).\n\n{1}", &[&codice, &coda]));
                    } else if codice != 0 {
                        f.attenzione(&titolo, tf("Aggiornamento non riuscito (codice {0}).\n\n{1}", &[&codice, &coda]));
                    } else {
                        f.stato(if via { t("Disinstallazione finita.") } else { t("Aggiornamento finito.") });
                    }
                    s.carica(f);
                },
            );
        });
        if irreversibile {
            // una disinstallazione non si annulla: la domanda parte da «No»
            f.segna_irreversibile();
        }
    }

    /// La nota sotto il filtro e se e' un errore (sistema non supportato).
    fn nota(&self) -> (String, bool) {
        match self.fam {
            Some(fam) => (
                tf(
                    "Tutti i programmi installati ({0}). Spunta quelli da aggiornare o da disinstallare, oppure «Aggiorna tutto». I permessi li chiede il sistema.",
                    &[&fam],
                ),
                false,
            ),
            None if ambiente::mac() => (t("Serve Homebrew (brew.sh)."), true),
            None => (t("Sistema non supportato: servono apt, dnf, zypper o pacman."), true),
        }
    }
}

impl Scheda for Installati {
    fn titolo(&self) -> &'static str {
        "Programmi installati"
    }

    fn sezione(&self) -> &'static str {
        "Installati"
    }

    crate::usa_campi!();

    fn mostrata(&mut self, _f: &mut Finestra) {
        self.leggi_automatici();
    }

    fn disegna(&mut self, ui: &mut Ui, f: &mut Finestra) {
        let p = f.palette();
        ui.horizontal(|ui| {
            self.campi.campo(ui, "cerca", &t("Cerca"), 260.0);
            self.campi.casella(ui, "solo_nuovi", &t("Solo con aggiornamenti"));
        });
        if self.filtro_ora() != self.filtro {
            self.riempi();
        }
        let (nota, errore) = self.nota();
        ui.label(RichText::new(nota).color(if errore { p.errore } else { p.tenue }));
        super::programmi::legenda(ui, p, &self.urgenze, &self.stati, f.si_puo_fermare());
        ui.add_space(6.0);
        let voci = [
            segna("Avvia ricerca"),
            segna("Aggiorna gli spuntati"),
            segna("Aggiorna tutto"),
            segna("Disinstalla gli spuntati"),
        ];
        match crate::tabella::Tabella::<()>::pulsanti(ui, p, &voci, !f.occupato()) {
            Some(0) => {
                self.pulisci_stati();
                self.carica(f);
            }
            Some(1) => self.aggiorna_spuntati(f),
            Some(2) => self.aggiorna_tutto(f),
            Some(3) => self.disinstalla_spuntati(f),
            _ => {}
        }
        let da_riprovare = if self.fam == Some("winget") { self.da_riprovare().len() } else { 0 };
        if da_riprovare > 0 {
            ui.add_space(4.0);
            let testo = tf("Riprova come amministratore ({0})", &[&da_riprovare]);
            if ui.add(crate::pulsanti::Pulsante::new(testo, p).attivo(!f.occupato())).clicked() {
                self.riprova_con_permesso(f);
            }
        }
        if matches!(self.fam, Some("winget" | "brew")) {
            ui.add_space(4.0);
            if ui.add(crate::pulsanti::Pulsante::new(t("Metti nell'aggiornamento automatico"), p).attivo(!f.occupato())).clicked() {
                self.metti_in_automatico(f);
            }
            ui.add_space(4.0);
            if ui.add(crate::pulsanti::Pulsante::new(t("Apri la lista degli aggiornamenti automatici"), p)).clicked() {
                f.all_app(crate::scheda::Richiesta::Vai("Aggiornamenti automatici".to_string()));
            }
        }
        {
            let stati = self.stati.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.tab.colonna_passo = 3; // «disponibile»
            self.tab.segna(|id| (self.urgenze.get(id).copied(), stati.get(id).copied()));
        }
        self.tab.verdi(|id| self.automatici.contains(id));
        if !self.automatici.is_empty() {
            ui.horizontal(|ui| {
                crate::tabella::spunta_verde(ui, p);
                ui.label(RichText::new(t(crate::tabella::AUTOMATICO)).color(p.tenue));
            });
        }
        self.tab.disegna(ui, p, f);
    }
}

/// Un comando per programma (winget o Homebrew).
pub(super) fn elementi(fam: &str, ids: &[String]) -> Vec<Elemento> {
    ids.iter()
        .map(|id| {
            let comando = if fam == "winget" { coda::comando_winget_uno(id) } else { coda::comando_brew_uno(id) };
            Elemento { ids: vec![id.clone()], comando }
        })
        .collect()
}

/// I primi 15 nomi, uno per riga, e «... e altri N».
fn elenco_breve(nomi: &[String]) -> String {
    let mut righe: Vec<String> = nomi.iter().take(15).map(|n| format!("• {n}")).collect();
    if nomi.len() > 15 {
        righe.push(tf("... e altri {0}", &[&(nomi.len() - 15)]));
    }
    righe.join("\n")
}

#[cfg(test)]
#[path = "prove/installati.rs"]
mod prove;
