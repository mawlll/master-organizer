// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Organizer contributors - written with Claude (Anthropic)
//! Il ponte fra l'app Android e il nucleo. L'app (Kotlin) chiama `Nucleo.chiama(json)` e riceve un
//! JSON: tutte le operazioni sono in [`ponte`]. Niente codice di Android qui dentro oltre a JNI.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod ponte;

#[cfg(test)]
mod prove;

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;

/// `space.multiutility.organizer.Nucleo.chiama(String): String`. Un errore (anche un arresto del
/// nucleo) diventa `{"ok": false, ...}`: l'app non si chiude mai per colpa del nucleo.
#[unsafe(no_mangle)]
pub extern "system" fn Java_space_multiutility_organizer_Nucleo_chiama<'a>(
    mut env: JNIEnv<'a>,
    _classe: JClass<'a>,
    richiesta: JString<'a>,
) -> jstring {
    let testo: String = env.get_string(&richiesta).map(Into::into).unwrap_or_default();
    let risposta = std::panic::catch_unwind(|| ponte::chiama(&testo))
        .unwrap_or_else(|_| r#"{"ok":false,"errore":"errore interno"}"#.to_string());
    env.new_string(risposta).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}
