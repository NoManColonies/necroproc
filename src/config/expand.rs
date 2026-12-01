//! The inline env resolver: `$VAR` / `${VAR}` references in launcher
//! config fields, expanded at spawn time. The expansion env is the
//! LAYERED agg the spawn path builds in the child-env merge order —
//! the daemon's env, then each env layer (file contents, then
//! hardcoded map) joining as it loads — so a field always expands
//! against the very env the child will receive. The substitution
//! itself is pure string work — NO shell (the child still execs the
//! final strings directly; a `sh -c` wrapper would break pid-as-handle,
//! launder crash signals into exit codes, and kill the shell instead of
//! the program).
//!
//! The grammar, deliberately small: `$NAME` and `${NAME}` where NAME is
//! `[A-Za-z_][A-Za-z0-9_]*`; `$$` escapes a literal `$`. A `$` not
//! followed by a name start, `{`, or another `$` stays literal, and a
//! malformed `${…}` (unterminated, or a non-name inside the braces)
//! stays literal too — those are not references, so the resolver does
//! not speak for them. An UNDEFINED reference is the one failure: it
//! names the variable ([`MissingVar`]) — no empty expansions, no
//! literal pass-throughs (a half-resolved cwd spawning in the wrong
//! directory silently is the worst outcome).
//!
//! Values feed later expansions: the launcher fields expand once
//! against the agg given to [`expand`], and the spawn path's env layers
//! expand their values sequentially into the agg as they load — env
//! MAPS in declaration order, env FILES in line order — so a value may
//! reference an earlier entry of its own layer or any layer above.
//! Loaded values are never RE-expanded. (A file's own PATH still
//! expands before its contents load — the spawn path's ordering keeps
//! a file from feeding its own path.)

use std::collections::BTreeMap;

/// One undefined reference: the variable's NAME, for the failure to
/// speak (`cwd: $NOPE/dir — NOPE is not set`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingVar {
    pub var: String,
}

impl std::fmt::Display for MissingVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not set", self.var)
    }
}

/// Expand every `$NAME` / `${NAME}` in `value` against `env`, or name
/// the first undefined variable. `$$` escapes a literal dollar; a
/// `$` that opens no reference (and a malformed `${…}`) stays literal.
pub fn expand(value: &str, env: &BTreeMap<String, String>) -> Result<String, MissingVar> {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        // A dollar: escape, reference, or literal — in that order.
        match chars.peek() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some('{') => {
                chars.next();
                // The braced form: everything up to `}` must be a name.
                let mut name = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    name.push(next);
                }
                if closed && is_name(&name) {
                    out.push_str(lookup(&name, env)?);
                } else {
                    // Not a reference — the bytes stand as written.
                    out.push_str("${");
                    out.push_str(&name);
                    if closed {
                        out.push('}');
                    }
                }
            }
            Some(c) if is_name_start(*c) => {
                let mut name = String::new();
                name.push(*c);
                chars.next();
                // The name extends over every name byte; the first
                // non-name byte STAYS for the next scan turn — a `$`
                // there opens the next reference.
                while let Some(&next) = chars.peek() {
                    if is_name_continue(next) {
                        name.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push_str(lookup(&name, env)?);
            }
            _ => out.push('$'),
        }
    }
    Ok(out)
}

fn lookup<'a>(name: &str, env: &'a BTreeMap<String, String>) -> Result<&'a str, MissingVar> {
    env.get(name).map(String::as_str).ok_or_else(|| MissingVar {
        var: name.to_string(),
    })
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(is_name_start) && chars.all(is_name_continue)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn the_two_forms_expand_and_concatenate() {
        let env = env(&[("BIN", "/usr/local"), ("APP_CONF", "prod.yaml")]);
        assert_eq!(expand("$BIN/api", &env).unwrap(), "/usr/local/api");
        assert_eq!(
            expand("--config=${APP_CONF}", &env).unwrap(),
            "--config=prod.yaml"
        );
        assert_eq!(expand("$BIN", &env).unwrap(), "/usr/local");
        // Several references in one string; adjacent and back-to-back.
        assert_eq!(
            expand("${BIN}/x$BIN${APP_CONF}$APP_CONF", &env).unwrap(),
            "/usr/local/x/usr/localprod.yamlprod.yaml"
        );
    }

    #[test]
    fn a_dollar_dollar_is_a_literal_dollar() {
        let env = env(&[("V", "x")]);
        assert_eq!(expand("price $$5", &env).unwrap(), "price $5");
        // `$$` escapes, then the next reference still expands.
        assert_eq!(expand("$$$V", &env).unwrap(), "$x");
        // An escaped dollar survives even when `V` is defined.
        assert_eq!(expand("$$V", &env).unwrap(), "$V");
    }

    #[test]
    fn a_dollar_that_opens_no_reference_stays_literal() {
        let env = env(&[("V", "x")]);
        assert_eq!(expand("costs $5", &env).unwrap(), "costs $5");
        assert_eq!(expand("trailing $", &env).unwrap(), "trailing $");
        assert_eq!(expand("$ alone", &env).unwrap(), "$ alone");
    }

    #[test]
    fn a_malformed_brace_form_stays_literal() {
        let env = env(&[("V", "x")]);
        // Unterminated.
        assert_eq!(expand("${V", &env).unwrap(), "${V");
        // Not a name inside the braces.
        assert_eq!(expand("${1BAD}", &env).unwrap(), "${1BAD}");
        assert_eq!(expand("${}", &env).unwrap(), "${}");
        assert_eq!(expand("${A B}", &env).unwrap(), "${A B}");
    }

    #[test]
    fn an_undefined_reference_names_the_variable() {
        let env = env(&[("HAVE", "x")]);
        let err = expand("$NOPE/dir", &env).unwrap_err();
        assert_eq!(err.var, "NOPE");
        assert_eq!(err.to_string(), "NOPE is not set");
        // The braced form names it the same way.
        assert_eq!(expand("${ALSO_NOPE}", &env).unwrap_err().var, "ALSO_NOPE");
        // The FIRST undefined reference is the one named.
        assert_eq!(expand("$A$B", &env).unwrap_err().var, "A");
    }

    #[test]
    fn the_name_grammar_is_shell_shaped() {
        let have = env(&[("HAVE", "y")]);
        let env = env(&[("_ok1", "yes"), ("9bad", "no")]);
        // Digits cannot open a name — `$9bad` opens no reference at
        // all, so the whole text stands.
        assert_eq!(expand("$9bad", &env).unwrap(), "$9bad");
        assert_eq!(expand("$_ok1", &env).unwrap(), "yes");
        // The bare form ends at the first non-name byte.
        assert_eq!(expand("$HAVE.x", &have).unwrap(), "y.x");
    }

    #[test]
    fn values_are_taken_as_is_no_recursive_expansion() {
        let env = env(&[("A", "value of $B"), ("B", "leaf")]);
        assert_eq!(expand("$A", &env).unwrap(), "value of $B");
    }

    #[test]
    fn an_empty_string_and_an_empty_env_behave() {
        assert_eq!(expand("", &BTreeMap::new()).unwrap(), "");
        assert_eq!(
            expand("plain text", &BTreeMap::new()).unwrap(),
            "plain text"
        );
        assert_eq!(expand("$ONLY", &BTreeMap::new()).unwrap_err().var, "ONLY");
    }
}
