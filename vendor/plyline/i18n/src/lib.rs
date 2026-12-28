// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tłumaczenia komunikatów silnika i drukarek. Kluczem jest tekst angielski (jak `t()`
//! w interfejsie); słownik to zawartość pliku `lang/<kod>.json` – ustawia go aplikacja
//! przy zmianie języka. Bez słownika komunikaty są po angielsku.
//!
//! ```
//! use i18n::{tr, trn};
//! let s = tr!("Mesh is not watertight ({n} open edges)", n = 3);
//! assert_eq!(s, "Mesh is not watertight (3 open edges)");
//! assert_eq!(trn!(2, "{n} layer|{n} layers"), "2 layers");
//! ```

use std::collections::HashMap;
use std::sync::RwLock;

struct Dict {
    code: String,
    map: HashMap<String, String>,
}

static DICT: RwLock<Option<Dict>> = RwLock::new(None);

/// Ustawia słownik (pary klucz angielski → tłumaczenie; `"en"` – kod języka).
/// Pusty słownik albo `None` – komunikaty po angielsku.
pub fn set_dictionary(map: Option<HashMap<String, String>>) {
    let d = map.map(|m| Dict { code: m.get("en").cloned().unwrap_or_else(|| "en".into()), map: m });
    if let Ok(mut g) = DICT.write() {
        *g = d;
    }
}

/// Kod bieżącego języka.
pub fn language() -> String {
    DICT.read().ok().and_then(|g| g.as_ref().map(|d| d.code.clone())).unwrap_or_else(|| "en".into())
}

/// Tłumaczenie klucza (bez parametrów); brak tłumaczenia – sam klucz.
pub fn lookup(key: &str) -> String {
    DICT.read().ok().and_then(|g| g.as_ref().and_then(|d| d.map.get(key).filter(|v| !v.is_empty()).cloned())).unwrap_or_else(|| key.to_string())
}

/// Wstawia parametry `{nazwa}`.
pub fn fill(mut s: String, params: &[(&str, String)]) -> String {
    for (k, v) in params {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// Indeks formy liczby mnogiej (kolejność kategorii CLDR jak w interfejsie:
/// angielski one|other, polski one|few|many|other). Inne języki: one|other.
pub fn plural_index(n: f64, code: &str) -> usize {
    let int = n.fract() == 0.0 && n >= 0.0;
    let i = n.abs() as u64;
    match code.split(['-', '_']).next().unwrap_or("") {
        "pl" => {
            if !int {
                3
            } else if i == 1 {
                0
            } else if (2..=4).contains(&(i % 10)) && !(12..=14).contains(&(i % 100)) {
                1
            } else {
                2
            }
        }
        _ => usize::from(!(int && i == 1)),
    }
}

/// Forma liczby mnogiej z tłumaczenia z formami rozdzielonymi „|”.
pub fn plural(n: f64, translated: String) -> String {
    let forms: Vec<&str> = translated.split('|').collect();
    let i = plural_index(n, &language()).min(forms.len() - 1);
    forms[i].to_string()
}

/// Tłumaczenie: `tr!("Text {name}", name = value)`. Pierwszy argument musi być literałem
/// (skrypt `npm run lang` zbiera klucze z kodu).
#[macro_export]
macro_rules! tr {
    ($key:literal) => {
        $crate::lookup($key)
    };
    ($key:literal, $($name:ident = $val:expr),+ $(,)?) => {
        $crate::fill($crate::lookup($key), &[$((stringify!($name), ($val).to_string())),+])
    };
}

/// Liczba mnoga: `trn!(n, "{n} layer|{n} layers")` – formy rozdzielone „|”, `{n}` wstawiane.
#[macro_export]
macro_rules! trn {
    ($n:expr, $key:literal $(, $name:ident = $val:expr)* $(,)?) => {{
        let n = $n;
        $crate::fill(
            $crate::plural(n as f64, $crate::lookup($key)),
            &[("n", n.to_string()) $(, (stringify!($name), ($val).to_string()))*],
        )
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    enum E {
        #[error("{}", tr!("Cannot connect to {host}: {err}", host = .0, err = .1))]
        Connect(String, String),
    }

    #[test]
    fn translate_and_plural() {
        assert_eq!(tr!("Hello {who}", who = "X"), "Hello X");
        let mut m = HashMap::new();
        m.insert("en".into(), "pl".into());
        m.insert("Hello {who}".into(), "Cześć {who}".into());
        m.insert("{n} layer|{n} layers".into(), "{n} warstwa|{n} warstwy|{n} warstw|{n} warstwy".into());
        m.insert("Cannot connect to {host}: {err}".into(), "Nie można połączyć się z {host}: {err}".into());
        set_dictionary(Some(m));
        assert_eq!(tr!("Hello {who}", who = "X"), "Cześć X");
        assert_eq!(trn!(1, "{n} layer|{n} layers"), "1 warstwa");
        assert_eq!(trn!(3, "{n} layer|{n} layers"), "3 warstwy");
        assert_eq!(trn!(5, "{n} layer|{n} layers"), "5 warstw");
        assert_eq!(trn!(22, "{n} layer|{n} layers"), "22 warstwy");
        assert_eq!(trn!(12, "{n} layer|{n} layers"), "12 warstw");
        assert_eq!(E::Connect("a".into(), "b".into()).to_string(), "Nie można połączyć się z a: b");
        set_dictionary(None);
        assert_eq!(trn!(1, "{n} layer|{n} layers"), "1 layer");
    }
}
