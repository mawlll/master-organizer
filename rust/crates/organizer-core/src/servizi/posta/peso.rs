// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Quanto costa leggere una pagina HTML, prima di leggerla davvero.
//!
//! Poche centinaia di KB di `<div>` mai chiusi tengono occupato il lettore per minuti, e qualche
//! migliaio di `<font>` aperti si moltiplica per ogni paragrafo che segue. Qui passa lo stesso
//! lettore, che pero' non costruisce niente: conta gli elementi e i passi, e si ferma al tetto.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, ParseOpts, QualName, local_name, ns, parse_fragment};

/// Un messaggio vero, anche una newsletter enorme, sta sotto di decine di volte.
const ELEMENTI: usize = 400_000;
const PASSI: usize = 60_000_000;
/// L'elenco dei `<b>` e `<font>` aperti il lettore lo scorre senza farcelo sapere: li' vale l'orologio.
const TEMPO: Duration = Duration::from_secs(10);

/// Vero se la pagina si puo' leggere in tempo e memoria ragionevoli.
pub fn leggibile(html: &str) -> bool {
    // per ognuno di questi il filtro risale tutta la pagina
    if html.as_bytes().windows(15).any(|w| w.eq_ignore_ascii_case(b"selectedcontent")) {
        return false;
    }
    let conti = Rc::new(Conti::default());
    // lo stesso inizio che usa ammonia: il conto e' quello che fara' lei
    let mut lettore = parse_fragment(Conta(conti.clone()), ParseOpts::default(), nome(), vec![], false);
    let inizio = Instant::now();
    for (n, pezzo) in html.split_inclusive('>').enumerate() {
        lettore.process(StrTendril::from_slice(pezzo));
        if conti.elementi.get() > ELEMENTI || conti.passi.get() > PASSI || (n % 64 == 0 && inizio.elapsed() > TEMPO) {
            return false;
        }
    }
    true
}

fn nome() -> QualName {
    QualName::new(None, ns!(html), local_name!("div"))
}

#[derive(Default)]
struct Conti {
    elementi: Cell<usize>,
    passi: Cell<usize>,
}

struct Conta(Rc<Conti>);

impl Conta {
    fn passo(&self) {
        self.0.passi.set(self.0.passi.get() + 1);
    }
    fn nuovo(&self, nome: QualName) -> Rc<QualName> {
        self.0.elementi.set(self.0.elementi.get() + 1);
        Rc::new(nome)
    }
}

impl TreeSink for Conta {
    type Handle = Rc<QualName>;
    type Output = ();
    type ElemName<'a> = &'a QualName;

    fn finish(self) {}
    fn parse_error(&self, _: Cow<'static, str>) {}
    fn get_document(&self) -> Self::Handle {
        Rc::new(nome())
    }
    fn elem_name<'a>(&'a self, n: &'a Self::Handle) -> &'a QualName {
        self.passo();
        n
    }
    fn create_element(&self, nome: QualName, _: Vec<Attribute>, _: ElementFlags) -> Self::Handle {
        self.nuovo(nome)
    }
    fn create_comment(&self, _: StrTendril) -> Self::Handle {
        self.nuovo(nome())
    }
    fn create_pi(&self, _: StrTendril, _: StrTendril) -> Self::Handle {
        self.nuovo(nome())
    }
    fn append(&self, _: &Self::Handle, _: NodeOrText<Self::Handle>) {}
    fn append_based_on_parent_node(&self, _: &Self::Handle, _: &Self::Handle, _: NodeOrText<Self::Handle>) {}
    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}
    fn get_template_contents(&self, n: &Self::Handle) -> Self::Handle {
        n.clone()
    }
    fn same_node(&self, a: &Self::Handle, b: &Self::Handle) -> bool {
        self.passo();
        Rc::ptr_eq(a, b)
    }
    fn set_quirks_mode(&self, _: QuirksMode) {}
    fn append_before_sibling(&self, _: &Self::Handle, _: NodeOrText<Self::Handle>) {}
    fn add_attrs_if_missing(&self, _: &Self::Handle, _: Vec<Attribute>) {}
    fn remove_from_parent(&self, _: &Self::Handle) {}
    fn reparent_children(&self, _: &Self::Handle, _: &Self::Handle) {}
}
