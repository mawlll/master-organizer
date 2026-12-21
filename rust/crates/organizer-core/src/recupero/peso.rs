// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Disco veloce: l'albero di un disco NTFS intero preso dalla sua MFT, senza aprire le cartelle una
//! per una. Dice le stesse cose di [`disco::scansiona`], piu' le cartelle chiuse a chi usa il PC.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use super::ntfs::{Peso, Volume, peso};
use super::scansione::giro_mft;
use crate::base::{Avanzamento, Ferma};
use crate::lingua::t;
use crate::spazio::disco::{self, Albero, Voce};
use crate::{Errore, Esito};

/// La radice del disco nella MFT; i numeri sotto [`PRIMO`] sono i file di servizio di NTFS.
const RADICE: u64 = 5;
const PRIMO: u64 = 24;

#[derive(Default)]
struct Raccolto {
    voci: Vec<(u64, Peso)>,
    /// il resto di un file che non sta in una registrazione sola
    seguiti: Vec<(u64, Peso)>,
}

/// La lettera, se `radice` e' un disco intero (`C:\\`): solo quelli si leggono cosi'.
pub fn disco_intero(radice: &Path) -> Option<char> {
    let s = radice.to_str()?;
    let mut c = s.strip_prefix(r"\\?\").unwrap_or(s).chars();
    let lettera = c.next().filter(char::is_ascii_alphabetic)?;
    (c.next() == Some(':') && matches!(c.next(), None | Some('\\' | '/')) && c.next().is_none()).then(|| lettera.to_ascii_uppercase())
}

/// L'albero del disco `vol`, che sta in `radice`. Una parte illeggibile e' un errore: mancherebbero
/// file senza che si veda. Con `fisica` falso conta la lunghezza dei file.
pub fn albero(vol: &Volume, radice: &Path, fisica: bool, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Albero> {
    // la lettura veloce passa dalla MFT: FAT ed exFAT non ce l'hanno
    if vol.fat.is_some() {
        return Err(Errore::valore(t("questo disco non è in formato NTFS")));
    }
    let giro = giro_mft(vol, ferma, avanzamento, |r: &mut Raccolto, numero, reg| {
        let Some(x) = peso(reg) else { return };
        match x.base {
            Some((base, _)) => r.seguiti.push((base, x)),
            None if numero >= PRIMO => r.voci.push((numero, x)),
            None => {}
        }
    })?;
    if giro.illeggibili > 0 {
        return Err(Errore::esecuzione(t("Il disco ha parti che non si leggono: copialo prima che peggiori.")));
    }
    let (mut voci, mut seguiti) = (Vec::new(), HashMap::<u64, Vec<Peso>>::new());
    for r in giro.raccolti {
        voci.push(r.voci);
        for (base, x) in r.seguiti {
            seguiti.entry(base).or_default().push(x);
        }
    }
    let mut dentro: HashMap<u64, Vec<Voce>> = HashMap::new();
    for (numero, mut x) in voci.into_iter().flatten() {
        for s in seguiti.remove(&numero).unwrap_or_default() {
            if s.base.is_some_and(|(_, seq)| seq == x.seq) {
                x.nome = x.nome.or(s.nome);
                x.lungo = x.lungo.or(s.lungo);
                x.occupa = x.occupa.saturating_add(s.occupa);
                x.altrove |= s.altrove;
            }
        }
        let Some(nome) = x.nome.filter(|_| !x.altrove) else { continue };
        let byte = match (x.cartella, fisica) {
            (true, _) => 0,
            (false, true) => x.occupa,
            (false, false) => x.lungo.unwrap_or(0),
        };
        dentro.entry(nome.padre).or_default().push(Voce { nome: nome.testo, byte, cartella: x.cartella, numero });
    }
    // ogni cartella si prende una volta sola: un indice rotto che gira in tondo non blocca niente
    let dentro = Mutex::new(dentro);
    let prendi = |_: &Path, numero: u64| {
        let voci = dentro.lock().ok().and_then(|mut d| d.remove(&numero)).unwrap_or_default();
        (voci, Vec::new(), true)
    };
    Ok(disco::costruisci(radice.to_path_buf(), RADICE, ferma, avanzamento, &prendi))
}

/// Legge un disco intero dalla MFT: apre il disco in sola lettura, se serve col permesso di
/// amministratore. Se non ci riesce chi chiama usa [`disco::scansiona`].
pub fn disco_veloce(lettera: char, ferma: Option<&Ferma>, avanzamento: Avanzamento) -> Esito<Albero> {
    let vol = super::apri(lettera)?;
    albero(&vol, Path::new(&format!("{lettera}:\\")), true, ferma, avanzamento)
}
