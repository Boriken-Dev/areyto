//! The text form of a query, for people and the search box.
//!
//! Terms are separated by spaces; double quotes keep a value with spaces together. A term is `facet:value` (equal),
//! `facet:op:value` with a word operator (`under`, `within`, `during`, `in`, `text`, `exists`), or `facet<op>value`
//! with a comparison (`>=`, `<=`, `!=`, `>`, `<`, `=`). A leading `-` puts the term in `not`; a bare word is a text
//! search over every text value.
//!
//! ```
//! use areyto_core::query::{Term, op, text};
//!
//! let q = text::parse(r#"type:comic writer:"Brian K. Vaughan" volume>=2 -label:cat"#)?;
//! assert_eq!(q.all[1], Term::new("writer", op::EQ, "Brian K. Vaughan"));
//! assert_eq!(q.not, [Term::new("label", op::EQ, "cat")]);
//! # Ok::<(), areyto_core::Error>(())
//! ```

use super::{Query, Term, field, op};
use crate::{Error, Result};

/// The comparisons written between a facet and its value, longest first where they share a character.
const COMPARISONS: [&str; 6] = [op::GE, op::LE, op::NE, op::GT, op::LT, op::EQ];

/// Parses the text form.
///
/// # Errors
///
/// [`Error::Invalid`] for an unterminated quote or a term with no facet.
pub fn parse(source: &str) -> Result<Query> {
    let mut query = Query::default();
    for (token, negated) in tokens(source)? {
        let term = term(&token)?;
        if negated {
            query.not.push(term);
        } else {
            query.all.push(term);
        }
    }
    Ok(query)
}

/// The tokens, quotes removed, each with whether it began with `-`.
fn tokens(source: &str) -> Result<Vec<(String, bool)>> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut negated = false;
    let mut started = false;
    for c in source.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    found.push((core::mem::take(&mut current), negated));
                }
                negated = false;
                started = false;
            }
            '-' if !started => {
                negated = true;
                started = true;
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return Err(Error::Invalid(format!(
            "an unterminated quote in '{source}'"
        )));
    }
    if started {
        found.push((current, negated));
    }
    Ok(found)
}

/// One term from its token.
fn term(token: &str) -> Result<Term> {
    let colon = token.find(':');
    let comparison = COMPARISONS
        .iter()
        .filter_map(|op| token.find(op).map(|at| (at, *op)))
        .min_by_key(|(at, op)| (*at, usize::MAX - op.len()));
    let term = match (colon, comparison) {
        (Some(c), Some((at, _))) if c < at => colon_term(token, c),
        (Some(c), None) => colon_term(token, c),
        (_, Some((at, op))) => Term::new(&token[..at], op, &token[at + op.len()..]),
        (None, None) => Term::new(field::ANY_TEXT, op::TEXT, token),
    };
    if term.facet.is_empty() {
        return Err(Error::Invalid(format!("'{token}' names no facet")));
    }
    Ok(term)
}

/// `facet:value` or `facet:op:value`, split at the first colon `at`.
fn colon_term(token: &str, at: usize) -> Term {
    let facet = &token[..at];
    let rest = &token[at + 1..];
    let (word, value) = rest.split_once(':').unwrap_or((rest, ""));
    if op::WORDS.contains(&word) {
        Term::new(facet, word, value)
    } else {
        Term::new(facet, op::EQ, rest)
    }
}
