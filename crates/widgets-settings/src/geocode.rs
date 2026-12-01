//! City search (Open-Meteo geocoding API), for the Weather page.
//!
//! Only the typed name is sent. The request blocks: it runs on a worker thread, never on the UI one.

use serde_json::Value;
use std::time::Duration;

const API: &str = "https://geocoding-api.open-meteo.com/v1/search";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Found(Place),
    NotFound,
    Failed(String),
}

pub fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

pub fn parse(body: &str) -> Lookup {
    let Ok(data) = serde_json::from_str::<Value>(body) else {
        return Lookup::Failed("unreadable response".to_string());
    };
    let Some(hit) = data
        .get("results")
        .and_then(|r| r.as_array())
        .and_then(|r| r.first())
    else {
        return Lookup::NotFound;
    };
    let (Some(name), Some(lat), Some(lon)) = (
        hit.get("name").and_then(|v| v.as_str()),
        hit.get("latitude").and_then(|v| v.as_f64()),
        hit.get("longitude").and_then(|v| v.as_f64()),
    ) else {
        return Lookup::Failed("incomplete result".to_string());
    };
    Lookup::Found(Place {
        name: name.to_string(),
        country: hit
            .get("country")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        lat: round4(lat),
        lon: round4(lon),
    })
}

/// Looks up `name`. Blocking (up to 10 s).
pub fn search(name: &str) -> Lookup {
    let url = format!("{API}?name={}&count=1&language=en", url_encode(name));
    let body = ureq::get(&url)
        .header("User-Agent", "cosmic-widgets-settings")
        .config()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .call()
        .map_err(|e| e.to_string())
        .and_then(|mut r| {
            r.body_mut()
                .with_config()
                .limit(1_000_000)
                .read_to_string()
                .map_err(|e| e.to_string())
        });
    match body {
        Ok(text) => parse(&text),
        Err(e) => Lookup::Failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_percent_encoded() {
        assert_eq!(url_encode("Paris"), "Paris");
        assert_eq!(url_encode("Saint-\u{c9}tienne"), "Saint-%C3%89tienne");
        assert_eq!(url_encode("New York"), "New%20York");
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
    }

    #[test]
    fn the_first_hit_is_kept_and_rounded() {
        let body = r#"{"results":[{"id":1,"name":"Lyon","latitude":45.74846,"longitude":4.84671,"country":"France"},
                                   {"name":"Lyon","latitude":1.0,"longitude":2.0}]}"#;
        assert_eq!(
            parse(body),
            Lookup::Found(Place {
                name: "Lyon".into(),
                country: "France".into(),
                lat: 45.7485,
                lon: 4.8467
            })
        );
    }

    #[test]
    fn no_result_is_not_an_error() {
        assert_eq!(parse(r#"{"generationtime_ms":0.2}"#), Lookup::NotFound);
        assert_eq!(parse(r#"{"results":[]}"#), Lookup::NotFound);
    }

    #[test]
    fn a_broken_answer_is_a_failure() {
        assert!(matches!(parse("<html>"), Lookup::Failed(_)));
        assert!(matches!(
            parse(r#"{"results":[{"name":"X"}]}"#),
            Lookup::Failed(_)
        ));
    }

    #[test]
    fn country_is_optional() {
        let body = r#"{"results":[{"name":"X","latitude":1,"longitude":2}]}"#;
        match parse(body) {
            Lookup::Found(p) => assert_eq!((p.country.as_str(), p.lat), ("", 1.0)),
            other => panic!("{other:?}"),
        }
    }
}
