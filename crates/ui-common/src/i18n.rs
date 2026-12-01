/// Replaces each `{name}` in `template` with its value.
pub fn tf(template: &str, args: &[(&str, &str)]) -> String {
    let mut s = template.to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_named_fields() {
        assert_eq!(tf("{a} and {b}", &[("a", "1"), ("b", "2")]), "1 and 2");
    }
}
