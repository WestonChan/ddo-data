use anyhow::{bail, Context};
use ra_ap_rustc_lexer::{tokenize, FrontmatterAllowed, TokenKind};
use std::path::Path;
use walkdir::WalkDir;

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
