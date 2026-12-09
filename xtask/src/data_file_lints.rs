use anyhow::{bail, Context};
use ddo_etl::corrections::CorrectionValue;
use ra_ap_rustc_lexer::{tokenize, FrontmatterAllowed, LiteralKind, TokenKind};
use std::path::Path;
use walkdir::WalkDir;

pub fn deny_missing_target_literals(roots: &[&Path]) -> anyhow::Result<()> {
    let missing_target = CorrectionValue::missing_target();
    let marker = missing_target.as_text().expect("a missing target is text");
    let mut findings = Vec::new();
    for root in roots {
        for entry in WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs")
                || path.ends_with("ddo-etl/src/corrections/missing_target.rs")
            {
                continue;
            }
            let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let mut position = 0;
            for token in tokenize(&source, FrontmatterAllowed::No) {
                let start = position;
                position += token.len as usize;
                let TokenKind::Literal { kind, suffix_start } = token.kind else {
                    continue;
                };
                if !matches!(
                    kind,
                    LiteralKind::Str { terminated: true }
                        | LiteralKind::ByteStr { terminated: true }
                        | LiteralKind::RawStr { n_hashes: Some(_) }
                        | LiteralKind::RawByteStr { n_hashes: Some(_) }
                ) {
                    continue;
                }
                let literal = &source[start..start + suffix_start as usize];
                let decoded = decoded_string_literal(literal);
                if decoded.as_deref() == Some(marker) {
                    let line = source[..start].matches('\n').count() + 1;
                    findings.push(format!(
                        "{}:{line}: use CorrectionValue::missing_target or its target predicates instead of the marker literal",
                        path.display()
                    ));
                }
            }
        }
    }
    findings.sort();
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

fn decoded_string_literal(literal: &str) -> Option<String> {
    let opening = literal.find('"')?;
    let closing = literal.rfind('"').filter(|&closing| closing > opening)?;
    let content = &literal[opening + 1..closing];
    if literal.starts_with('r') || literal.starts_with("br") {
        Some(content.to_owned())
    } else {
        decoded_string_content(content)
    }
}

fn decoded_string_content(content: &str) -> Option<String> {
    let mut characters = content.chars().peekable();
    let mut decoded = String::new();
    while let Some(character) = characters.next() {
        if character != '\\' {
            decoded.push(character);
            continue;
        }
        let escaped = match characters.next()? {
            '\\' => '\\',
            '"' => '"',
            '\'' => '\'',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            'x' => {
                let high = characters.next()?.to_digit(16)?;
                let low = characters.next()?.to_digit(16)?;
                char::from_u32(high * 16 + low)?
            }
            'u' => {
                if characters.next()? != '{' {
                    return None;
                }
                let mut digits = String::new();
                loop {
                    match characters.next()? {
                        '}' => break,
                        '_' => {}
                        digit => digits.push(digit),
                    }
                }
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            newline @ ('\n' | '\r') => {
                if newline == '\r' && characters.next()? != '\n' {
                    return None;
                }
                while characters.next_if(|next| matches!(next, ' ' | '\t' | '\n' | '\r')).is_some() {}
                continue;
            }
            _ => return None,
        };
        decoded.push(escaped);
    }
    Some(decoded)
}

pub fn deny_retired_mapper_identifiers(root: &Path) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut token_start = 0;
        for token in tokenize(&source, FrontmatterAllowed::No) {
            let token_end = token_start + token.len as usize;
            let written_identifier = &source[token_start..token_end];
            let identifier = written_identifier.trim_start_matches("r#");
            if matches!(token.kind, TokenKind::Ident | TokenKind::RawIdent)
                && (matches!(
                    identifier,
                    "HydratedEntity"
                        | "DIRECT_CHILD_TABLES"
                        | "NAMED_CHILD_REFERENCES"
                        | "TreeRowFields"
                        | "insert_tree_row"
                        | "hydrate_entity"
                        | "export_database_from_metadata"
                        | "export_database_with_wiki_overrides"
                ) || (identifier.len() > 3
                    && identifier.ends_with("Row")
                    && identifier.chars().next().is_some_and(char::is_uppercase)))
            {
                let line = source[..token_start].matches('\n').count() + 1;
                findings.push(format!(
                    "{}:{line}: retired data-file identifier {written_identifier}; use a domain type and its declaration",
                    path.display()
                ));
            }
            token_start = token_end;
        }
    }
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_target_literals_belong_to_the_declaring_module() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("corrections.rs");
        let missing_target = CorrectionValue::missing_target();
        let missing = missing_target.as_text().unwrap();
        let literal = format!("{missing:?}");
        let mut missed = Vec::new();
        for expression in [
            format!("x == Some({literal})"),
            format!("x != Some({literal})"),
            format!("text == {literal}"),
            format!("Some({literal}) == x"),
            format!("{literal} == text"),
            format!("matches!(x, Some({literal}))"),
            format!("match text {{ {literal} => true, _ => false }}"),
            format!("text.eq({literal})"),
            format!("text == &{literal}"),
            format!("text.starts_with({literal})"),
            format!("r##\"{missing}\"##"),
            format!("b{literal}"),
            format!("br#\"{missing}\"#"),
            format!("CorrectionValue::Text({literal}.into())"),
            format!("\"{}\"", missing.replacen(' ', "\\x20", 1)),
            format!("\"{}\"", missing.replace('b', "\\u{62}")),
            format!("\"{}\"", missing.replace("bonus", "\\\n    bonus")),
        ] {
            std::fs::write(&path, format!("fn read() {{\n    {expression}\n}}\n")).unwrap();
            match deny_missing_target_literals(&[folder.path()]) {
                Ok(()) => missed.push(expression),
                Err(error) => assert!(error.to_string().contains("corrections.rs:2"), "{error}"),
            }
        }
        assert!(missed.is_empty(), "unreported marker literals:\n{}", missed.join("\n"));
        for expression in [
            "CorrectionValue::missing_target()",
            "value.has_matching_target()",
            "\"a missing target needs correction\"",
            "\"\"",
        ] {
            std::fs::write(&path, format!("fn read() {{ {expression} }}\n")).unwrap();
            deny_missing_target_literals(&[folder.path()]).unwrap();
        }
        let declaring_path = folder.path().join("crates/ddo-etl/src/corrections/missing_target.rs");
        std::fs::create_dir_all(declaring_path.parent().unwrap()).unwrap();
        std::fs::write(&declaring_path, format!("const MARKER: &str = {literal};")).unwrap();
        deny_missing_target_literals(&[folder.path()]).unwrap();
    }

    #[test]
    fn retired_mapper_identifiers_fail_with_file_and_line() {
        let folder = tempfile::tempdir().unwrap();
        for identifier in [
            "HydratedEntity",
            "r#HydratedEntity",
            "ModifierRow",
            "r#ModifierRow",
            "FeatRowRow",
            "DIRECT_CHILD_TABLES",
            "NAMED_CHILD_REFERENCES",
            "TreeRowFields",
            "insert_tree_row",
            "hydrate_entity",
            "export_database_from_metadata",
            "export_database_with_wiki_overrides",
        ] {
            let path = folder.path().join("mapping.rs");
            std::fs::write(&path, format!("\nstruct {identifier};\n")).unwrap();
            let error = deny_retired_mapper_identifiers(folder.path())
                .expect_err(&format!("accepted retired identifier {identifier}"))
                .to_string();
            assert!(error.contains("mapping.rs:2"), "{error}");
            assert!(error.contains(identifier), "{error}");
        }
    }

    #[test]
    fn retired_names_in_strings_are_not_mapping_code() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("message.rs"), "const MESSAGE: &str = \"HydratedEntity\";\n").unwrap();
        deny_retired_mapper_identifiers(folder.path()).unwrap();
    }
}
