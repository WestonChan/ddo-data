use anyhow::{bail, Context};
use ddo_etl::corrections::CorrectionValue;
use ddo_etl::tree::{AppliedCorrection, Citation, EntityIdentity, PackException, Redirect, RemovedEntry};
use ra_ap_rustc_lexer::{tokenize, FrontmatterAllowed, LiteralKind, TokenKind};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const ANNOTATION_TABLES: [&str; 6] = [
    PackException::TABLE,
    AppliedCorrection::TABLE,
    Citation::TABLE,
    RemovedEntry::TABLE,
    EntityIdentity::TABLE,
    Redirect::TABLE,
];

const DECLARED_ANNOTATION_TABLES: [&str; 3] = [AppliedCorrection::TABLE, Citation::TABLE, RemovedEntry::TABLE];

pub fn deny_test_file_basename_lookups(roots: &[&Path]) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for root in roots {
        let test_files = declared_test_files(root)?;
        for entry in WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let is_test_file = path.strip_prefix(root)?.starts_with("tests") || test_files.contains(path);
            let tokens = code_tokens(&source);
            for offset in basename_lookup_offsets(&tokens, test_code_start(&tokens, is_test_file)) {
                let line = source[..offset].matches('\n').count() + 1;
                findings.push(format!(
                    "{}:{line}: test input selected by basename; join the exact path instead",
                    path.display()
                ));
            }
        }
    }
    findings.sort();
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

fn code_tokens(source: &str) -> Vec<(usize, &str)> {
    let mut position = 0;
    tokenize(source, FrontmatterAllowed::No)
        .filter_map(|token| {
            let start = position;
            position += token.len as usize;
            (!matches!(
                token.kind,
                TokenKind::Whitespace | TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }
            ))
            .then_some((start, &source[start..position]))
        })
        .collect()
}

fn is_test_attribute(tokens: &[(usize, &str)]) -> bool {
    tokens.iter().map(|token| token.1).eq(["#", "[", "cfg", "(", "test", ")", "]"])
}

fn test_code_start(tokens: &[(usize, &str)], is_test_file: bool) -> usize {
    if is_test_file {
        0
    } else {
        tokens.windows(7).find(|attribute| is_test_attribute(attribute)).map_or(usize::MAX, |attribute| attribute[0].0)
    }
}

fn declared_test_files(root: &Path) -> anyhow::Result<BTreeSet<PathBuf>> {
    let mut test_files = BTreeSet::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let tokens = code_tokens(&source);
        for declaration in tokens.windows(10) {
            if !is_test_attribute(&declaration[..7]) || declaration[7].1 != "mod" || declaration[9].1 != ";" {
                continue;
            }
            let parent = path.parent().expect("a source file has a parent");
            let stem = path.file_stem().expect("a source file has a stem");
            let module_root = if ["lib", "main", "mod"].iter().any(|name| stem == *name) {
                parent.to_path_buf()
            } else {
                parent.join(stem)
            };
            let module = module_root.join(declaration[8].1.trim_start_matches("r#"));
            test_files.insert(module.with_extension("rs"));
            if module.is_dir() {
                for descendant in WalkDir::new(&module) {
                    test_files.insert(descendant?.into_path());
                }
            }
        }
    }
    Ok(test_files)
}

fn selects_one_entry(tokens: &[(usize, &str)]) -> bool {
    if tokens.len() < 3 || tokens[0].1 != "." {
        return false;
    }
    match tokens[1].1 {
        "next" | "last" | "nth" => tokens[2].1 == "(",
        "take" => tokens.get(2..5).is_some_and(|call| call.iter().map(|token| token.1).eq(["(", "1", ")"])),
        "collect" => {
            let Some(open) = tokens.iter().position(|token| token.1 == "(") else {
                return false;
            };
            tokens.get(open + 1..open + 3).is_some_and(|call| call[0].1 == ")" && call[1].1 == "[")
        }
        _ => false,
    }
}

fn basename_predicate(tokens: &[(usize, &str)]) -> bool {
    tokens.windows(4).any(|call| {
        if call[0].1 != "." || call[2].1 != "(" {
            return false;
        }
        match call[1].1.trim_start_matches("r#") {
            "file_name" | "file_stem" => call[3].1 == ")",
            "ends_with" => {
                decoded_string_literal(call[3].1).is_some_and(|name| !name.is_empty() && !name.contains(['/', '\\']))
            }
            _ => false,
        }
    })
}

fn basename_lookup_offsets(tokens: &[(usize, &str)], test_start: usize) -> Vec<usize> {
    let mut offsets = Vec::new();
    for (index, call) in tokens.windows(3).enumerate() {
        let method = call[1].1.trim_start_matches("r#");
        if call[0].0 < test_start
            || call[0].1 != "."
            || call[2].1 != "("
            || !matches!(method, "find" | "find_map" | "rfind" | "position" | "filter" | "filter_map" | "skip_while")
        {
            continue;
        }
        let mut depth = 1;
        let Some(end) = (index + 3..tokens.len()).find(|&cursor| {
            match tokens[cursor].1 {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            depth == 0
        }) else {
            continue;
        };
        if matches!(method, "filter" | "filter_map" | "skip_while") && !selects_one_entry(&tokens[end + 1..]) {
            continue;
        }
        if basename_predicate(&tokens[index + 3..end]) {
            offsets.push(call[0].0);
        }
    }
    offsets
}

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

pub fn deny_copied_ingredient_uses(roots: &[&Path]) -> anyhow::Result<()> {
    let fragment = ["selectyields_ingredient_id,system_id", "fromcrafting_recipes"].concat();
    let mut findings = Vec::new();
    for root in roots {
        for entry in WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs") || path.ends_with("ddo-model/src/schema.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            for (offset, token) in code_tokens(&source) {
                let Some(decoded) = decoded_string_literal(token) else { continue };
                let compact = decoded.chars().filter(|letter| !letter.is_whitespace()).collect::<String>();
                if compact.to_ascii_lowercase().contains(&fragment) {
                    let line = source[..offset].matches('\n').count() + 1;
                    findings.push(format!(
                        "{}:{line}: use ddo_model::schema::CRAFTING_INGREDIENT_USES instead of copying its query",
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

fn cost_only_relations(db: &rusqlite::Connection) -> anyhow::Result<BTreeSet<String>> {
    use ddo_model::enums::CostLineKind;
    let mut protected =
        CostLineKind::definition_kinds().map(|kind| kind.table_name().to_string()).collect::<BTreeSet<_>>();
    let columns = CostLineKind::definition_kinds().map(CostLineKind::column).collect::<BTreeSet<_>>();
    let relations = db
        .prepare("SELECT name,type FROM sqlite_schema WHERE type IN ('table','view')")?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut foreign_keys = Vec::new();
    for (name, kind) in &relations {
        if kind == "table" {
            let targets = db
                .prepare("SELECT [table] FROM pragma_foreign_key_list(?1)")?
                .query_map([name], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            foreign_keys.push((name, targets));
        } else {
            let exposed = db
                .prepare("SELECT name FROM pragma_table_info(?1)")?
                .query_map([name], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if exposed.iter().any(|column| columns.contains(column.as_str())) {
                protected.insert(name.clone());
            }
        }
    }
    loop {
        let previous_count = protected.len();
        for (name, targets) in &foreign_keys {
            if targets.iter().any(|target| protected.contains(target)) {
                protected.insert((*name).clone());
            }
        }
        if protected.len() == previous_count {
            return Ok(protected);
        }
    }
}

pub fn deny_separate_cost_line_readers(api_root: &Path) -> anyhow::Result<()> {
    let owner = api_root.join("routes/v1/cost_lines.rs");
    let db = rusqlite::Connection::open_in_memory()?;
    db.execute_batch(ddo_model::schema::ddl())?;
    let cost_tables = cost_only_relations(&db)?;
    let mut findings = Vec::new();
    for entry in WalkDir::new(api_root) {
        let entry = entry?;
        let path = entry.path();
        if path == owner || path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        for (offset, token) in code_tokens(&source) {
            let uses_projection = matches!(
                token.trim_start_matches("r#"),
                "CostLineKind" | "COST_LINE_REFERENCE_COLUMNS" | "COST_LINE_REFERENCE_JOINS"
            );
            let reads_costs = decoded_string_literal(token).is_some_and(|literal| {
                literal
                    .split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
                    .any(|word| cost_tables.iter().any(|table| word.eq_ignore_ascii_case(table)))
            });
            if uses_projection || reads_costs {
                let line = source[..offset].matches('\n').count() + 1;
                findings.push(format!("{}:{line}: read cost lines through routes/v1/cost_lines.rs", path.display()));
            }
        }
    }
    findings.sort();
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

struct SlotReadSite {
    path: &'static str,
    fields: &'static [&'static str],
    tables: &'static [&'static str],
    purpose: &'static str,
}

const RAW_SLOT_FIELDS: &[&str] = &["family", "variant", "is_rolled_on_drop"];
const SLOT_CHOICE_TABLES: &[&str] = &[
    "augment_slots",
    "socket_options",
    "crafting_recipe_groups",
    "crafting_recipes",
    "crafting_recipe_augments",
    "crafting_recipe_set_options",
];
const SLOT_READ_SITES: &[SlotReadSite] = &[
    SlotReadSite { path: "routes/v1/mod.rs", fields: &["family"], tables: &[], purpose: "The API introduction describes effect families; it contains no classification or SQL." },
    SlotReadSite { path: "routes/v1/items/slot_choices.rs", fields: &[], tables: SLOT_CHOICE_TABLES, purpose: "The sole declaration and readers of slot choice paths." },
    SlotReadSite { path: "db.rs", fields: &["family", "variant"], tables: &["crafting_recipe_groups"], purpose: "The shared slot metadata builder passes through labels and group names, and reads kind from the model view." },
    SlotReadSite { path: "routes/v1/items.rs", fields: &["family", "variant"], tables: &["crafting_recipe_groups", "crafting_recipes", "crafting_recipe_augments"], purpose: "Slot vocabulary filters and slot-type detail metadata; choices are delegated to slot_choices." },
    SlotReadSite { path: "routes/v1/augments.rs", fields: &["family"], tables: &["augment_slots", "crafting_recipe_augments", "crafting_recipes"], purpose: "Augment row metadata, fitting labels and recipe provenance; slot membership uses the declared paths." },
    SlotReadSite { path: "routes/v1/socket_option_sets.rs", fields: &["variant"], tables: &["socket_options", "crafting_recipe_groups", "crafting_recipes", "crafting_recipe_set_options"], purpose: "Option records and their prices, addressed by the choices reader or option-set identity." },
    SlotReadSite { path: "routes/v1/crafting.rs", fields: &["family", "variant"], tables: &["crafting_recipe_groups", "crafting_recipes", "crafting_recipe_augments", "crafting_recipe_set_options", "socket_options"], purpose: "Crafting system records, recipes, outputs and stations; slot choices are delegated." },
    SlotReadSite { path: "routes/v1/cost_lines.rs", fields: &[], tables: &["crafting_recipes", "crafting_recipe_groups"], purpose: "The shared cost-line reader locates recipe and group owners." },
    SlotReadSite { path: "routes/v1/version.rs", fields: &[], tables: &["crafting_recipes", "crafting_recipe_groups"], purpose: "Dataset row counts, without slot joins." },
    SlotReadSite { path: "routes/v1/bonuses.rs", fields: &["family"], tables: &[], purpose: "Effect-carrier augment family metadata, unrelated to slot classification." },
    SlotReadSite { path: "routes/v1/quests.rs", fields: &["family"], tables: &[], purpose: "Loot augment family metadata, unrelated to slot classification." },
    SlotReadSite { path: "routes/v1/response_schemas.rs", fields: &["family", "variant"], tables: &[], purpose: "Schema declarations for metadata fields, with no queries or classification." },
    SlotReadSite { path: "routes/v1/vocabularies.rs", fields: &["variant"], tables: &[], purpose: "Vocabulary macro variant identifiers, with no slot classification." },
];

fn production_tokens(source: &str) -> Vec<(usize, &str)> {
    let tokens = code_tokens(source);
    let mut result = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if tokens
            .get(index..index + 10)
            .is_some_and(|head| is_test_attribute(&head[..7]) && head[7].1 == "mod" && head[9].1 == "{")
        {
            index += 10;
            let mut depth = 1;
            while index < tokens.len() && depth > 0 {
                match tokens[index].1 {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {}
                }
                index += 1;
            }
        } else {
            result.push(tokens[index]);
            index += 1;
        }
    }
    result
}

fn sql_words(text: &str) -> Vec<String> {
    text.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

pub fn deny_separate_slot_choice_readers(api_root: &Path) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for entry in WalkDir::new(api_root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path)?;
        let tokens = production_tokens(&source);
        let site = SLOT_READ_SITES.iter().find(|site| path == api_root.join(site.path));
        let mut words = std::collections::BTreeMap::new();
        let mut literals = String::new();
        for (offset, token) in tokens {
            let text = decoded_string_literal(token);
            if let Some(text) = &text {
                literals.push_str(text);
            }
            for word in sql_words(text.as_deref().unwrap_or(token)) {
                words.entry(word).or_insert(offset);
            }
        }
        for word in sql_words(&literals) {
            words.entry(word).or_insert(0);
        }
        for (protected, field) in
            RAW_SLOT_FIELDS.iter().map(|name| (*name, true)).chain(SLOT_CHOICE_TABLES.iter().map(|name| (*name, false)))
        {
            let Some(offset) = words.get(protected) else {
                continue;
            };
            if site.is_some_and(
                |site| if field { site.fields.contains(&protected) } else { site.tables.contains(&protected) },
            ) {
                continue;
            }
            let line = source[..*offset].matches('\n').count() + 1;
            let rule = if field {
                "read slot kinds through slot_type_kinds or item_slot_kinds"
            } else {
                "read socket choices through items/slot_choices.rs"
            };
            let purpose = site.map_or("No raw slot readers are declared for this module.", |site| site.purpose);
            findings
                .push(format!("{}:{line}: {rule}; {protected} has no declared reader here. {purpose}", path.display()));
        }
    }
    if !findings.is_empty() {
        findings.sort();
        findings.dedup();
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

pub fn deny_copied_inherited_cost_fallbacks(roots: &[&Path]) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for root in roots {
        for entry in WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs") || path.ends_with("ddo-model/src/schema.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            for (index, line) in source.lines().enumerate() {
                let names_group_costs = line.contains("crafting_recipe_group_costs");
                let names_any_tier = line.contains("'any'");
                if names_group_costs && names_any_tier {
                    findings.push(format!(
                        "{}:{}: inherited-cost fallback belongs in the model's crafting cost views",
                        path.display(),
                        index + 1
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

pub fn deny_annotation_table_literals(root: &Path) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let production_length = source.split("#[cfg(test)]").next().unwrap_or(&source).len();
        let mut token_start = 0;
        let mut previous_code = "";
        for token in tokenize(&source, FrontmatterAllowed::No) {
            let token_end = token_start + token.len as usize;
            let text = &source[token_start..token_end];
            if token_start < production_length
                && matches!(token.kind, TokenKind::Literal { .. })
                && previous_code != "in"
                && DECLARED_ANNOTATION_TABLES.iter().any(|table| text == format!("{table:?}"))
            {
                let line = source[..token_start].matches('\n').count() + 1;
                findings.push(format!(
                    "{}:{line}: {text} names an annotation table; use its declared TABLE constant",
                    path.display()
                ));
            }
            if !matches!(
                token.kind,
                TokenKind::Whitespace | TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }
            ) {
                previous_code = text;
            }
            token_start = token_end;
        }
    }
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

const CITATION_FIELD_READERS: &str = "tree/annotations.rs";

fn reads_citation_field(literal: &str) -> bool {
    let sql = literal.to_ascii_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    if !sql.contains("select ") {
        return false;
    }
    let words: Vec<&str> =
        sql.split(|character: char| !is_word_character(character)).filter(|word| !word.is_empty()).collect();
    let Some(table_position) =
        words.windows(2).position(|pair| matches!(pair[0], "from" | "join") && pair[1] == Citation::TABLE)
    else {
        return false;
    };
    let after_table = &words[table_position + 2..];
    let alias = match after_table.first() {
        Some(&"as") => after_table.get(1),
        other => other,
    }
    .copied()
    .filter(|word| !is_sql_keyword(word));
    sql.match_indices("field").any(|(position, _)| {
        let before = &sql[..position];
        let after = &sql[position + "field".len()..];
        let part_of_word = |character: Option<char>| character.is_some_and(is_word_character);
        if part_of_word(before.chars().next_back()) || part_of_word(after.chars().next()) {
            return false;
        }
        match before.strip_suffix('.') {
            None => true,
            Some(qualified_name) => {
                let owner = qualified_name.rsplit(|character: char| !is_word_character(character)).next();
                owner == Some(Citation::TABLE) || owner == alias
            }
        }
    })
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn is_sql_keyword(word: &str) -> bool {
    matches!(
        word,
        "where"
            | "on"
            | "join"
            | "left"
            | "inner"
            | "cross"
            | "group"
            | "order"
            | "limit"
            | "union"
            | "using"
            | "and"
            | "or"
    )
}

pub fn deny_citation_field_reads(roots: &[&Path]) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for root in roots {
        for entry in WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "rs") || path.ends_with(CITATION_FIELD_READERS) {
                continue;
            }
            let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let production_length = source.split("#[cfg(test)]").next().unwrap_or(&source).len();
            let mut token_start = 0;
            for token in tokenize(&source, FrontmatterAllowed::No) {
                let token_end = token_start + token.len as usize;
                if token_start < production_length
                    && matches!(token.kind, TokenKind::Literal { .. })
                    && reads_citation_field(&source[token_start..token_end])
                {
                    let line = source[..token_start].matches('\n').count() + 1;
                    findings.push(format!(
                        "{}:{line}: reads a citation's field; only {CITATION_FIELD_READERS} may",
                        path.display()
                    ));
                }
                token_start = token_end;
            }
        }
    }
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

pub fn deny_unlisted_records(tree_root: &Path) -> anyhow::Result<()> {
    let test_files = declared_test_files(tree_root)?;
    let registry_path = tree_root.join("schemas.rs");
    let registry =
        std::fs::read_to_string(&registry_path).with_context(|| format!("reading {}", registry_path.display()))?;
    let registry = registry.split_once("declared_records! {").map_or("", |(_, listed)| listed);
    let mut findings = Vec::new();
    for entry in WalkDir::new(tree_root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") || path.ends_with("records.rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let tokens = code_tokens(&source);
        let test_start = test_code_start(&tokens, test_files.contains(path));
        let code: Vec<_> = tokens.iter().take_while(|token| token.0 < test_start).map(|token| token.1).collect();
        for window in code.windows(4) {
            if window[0] == "struct" && window[2] == "in" && !registry.contains(&format!("::{},", window[1])) {
                findings.push(format!(
                    "{}: record {} is declared with database_record! but missing from declared_records! in schemas.rs",
                    path.display(),
                    window[1]
                ));
            }
        }
    }
    if !findings.is_empty() {
        bail!("{}", findings.join("\n"));
    }
    Ok(())
}

pub fn deny_generic_file_mappers(root: &Path) -> anyhow::Result<()> {
    let mut findings = Vec::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let production = source.split("#[cfg(test)]").next().unwrap_or(&source);
        if !matches!(path.strip_prefix(root)?.to_str(), Some("schemas.rs" | "schemas/catalog.rs" | "layout.rs")) {
            let mut offset = 0;
            let mut code_tokens = Vec::new();
            for token in tokenize(production, FrontmatterAllowed::No) {
                let end = offset + token.len as usize;
                if !matches!(
                    token.kind,
                    TokenKind::Whitespace | TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }
                ) {
                    code_tokens.push((&production[offset..end], offset));
                }
                offset = end;
            }
            for window in code_tokens.windows(4) {
                if window[0].0 == "toml"
                    && window[1].0 == ":"
                    && window[2].0 == ":"
                    && matches!(window[3].0, "Value" | "Table")
                {
                    let line = production[..window[0].1].matches('\n').count() + 1;
                    findings.push(format!(
                        "{}:{line}: untyped TOML belongs at the file input boundary; use the declared record",
                        path.display()
                    ));
                }
            }
        }
        let mut token_start = 0;
        for token in tokenize(&source, FrontmatterAllowed::No) {
            let token_end = token_start + token.len as usize;
            let identifier = &source[token_start..token_end];
            if token_start < production.len() && matches!(token.kind, TokenKind::Literal { .. }) {
                let sql = identifier.to_ascii_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
                for table in ANNOTATION_TABLES {
                    let inserted = sql.contains(&format!("insert into {table} ("));
                    let selected = sql
                        .split_once("select ")
                        .and_then(|(_, query)| query.split_once(&format!(" from {table}")))
                        .is_some_and(|(columns, _)| columns.contains(',') && !columns.contains("{}"));
                    if inserted || selected {
                        let line = source[..token_start].matches('\n').count() + 1;
                        findings.push(format!(
                            "{}:{line}: {table} columns must come from database_record!",
                            path.display()
                        ));
                    }
                }
            }
            if matches!(token.kind, TokenKind::Ident | TokenKind::RawIdent)
                && (matches!(
                    identifier.trim_start_matches("r#"),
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
                    "{}:{line}: retired data-file identifier {identifier}; use a domain type and its declaration",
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
    fn cost_only_relations_follow_schema_references() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::schema::ddl()).unwrap();
        let original = cost_only_relations(&db).unwrap();
        for kind in ddo_model::enums::CostLineKind::definition_kinds() {
            assert!(original.contains(kind.table_name()), "missing definition table: {}", kind.table_name());
        }
        for table in ["items", "crafting_ingredients", "vendor_currencies", "crafting_system_item_facts"] {
            assert!(!original.contains(table), "shared entity or facts view: {table}");
        }
        db.execute_batch(
            "CREATE TABLE probe_cost_child (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES item_lists(id));
            CREATE TABLE probe_cost_grandchild (parent_id INTEGER REFERENCES probe_cost_child(id));
            CREATE VIEW probe_cost_view AS SELECT NULL AS item_rule_id;",
        )
        .unwrap();
        let extended = cost_only_relations(&db).unwrap();
        for table in ["probe_cost_child", "probe_cost_grandchild", "probe_cost_view"] {
            assert!(extended.contains(table), "unguarded new cost relation: {table}");
        }
        assert!(original.is_subset(&extended));
        assert_eq!(extended.len(), original.len() + 3);
    }

    #[test]
    fn cost_line_queries_have_one_api_owner() {
        let root = tempfile::tempdir().unwrap();
        let owner = root.path().join("routes/v1/cost_lines.rs");
        std::fs::create_dir_all(owner.parent().unwrap()).unwrap();
        let copied = root.path().join("copied.rs");
        let declarations = [
            "const SQL: &str = r#\"SELECT * FROM CRAFTING_RECIPE_GROUP_COSTS\"#;",
            "const SQL: &str = \"SELECT * FROM crafting_\\x72ecipe_ingredients\";",
            "use ddo_model::schema::COST_LINE_REFERENCE_COLUMNS as OTHER;",
            "pub use ddo_model::schema::COST_LINE_REFERENCE_JOINS;",
            "fn review_probe() -> String { format!(\"SELECT id FROM {}\", ddo_model::enums::CostLineKind::ItemList.table_name()) }",
            "use ddo_model::enums::CostLineKind as OtherKind;",
            "pub use ddo_model::enums::CostLineKind;",
            "fn review_probe() { ddo_model::enums::CostLineKind::ALL.iter().map(|kind| kind.table_name()); }",
        ].into_iter().map(str::to_string);
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::schema::ddl()).unwrap();
        let declarations = declarations.chain(
            cost_only_relations(&db)
                .unwrap()
                .into_iter()
                .map(|table| format!("const SQL: &str = \"SELECT * FROM {table}\";")),
        );
        for declaration in declarations {
            std::fs::write(&owner, &declaration).unwrap();
            deny_separate_cost_line_readers(root.path()).unwrap();
            std::fs::write(&copied, &declaration).unwrap();
            let error = deny_separate_cost_line_readers(root.path()).unwrap_err().to_string();
            assert!(error.contains("copied.rs:1") && error.contains("cost_lines.rs"), "{declaration}: {error}");
            std::fs::remove_file(&copied).unwrap();
        }
        let second_copy = root.path().join("copy/routes/v1/cost_lines.rs");
        std::fs::create_dir_all(second_copy.parent().unwrap()).unwrap();
        std::fs::copy(&owner, &second_copy).unwrap();
        let error = deny_separate_cost_line_readers(root.path()).unwrap_err().to_string();
        assert!(error.contains("copy/routes/v1/cost_lines.rs"), "{error}");
    }

    #[test]
    fn slot_guards_reject_every_spelling_and_file_boundary() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            (
                "colour list through matches!",
                &[("copied.rs", r#"fn copied(row: serde_json::Value) -> bool { matches!(row["variant"].as_str(), Some("blue" | "green")) }"#)],
            ),
            (
                "colour list bound as SQL parameters",
                &[("copied.rs", r#"fn copied(db: &rusqlite::Connection) -> rusqlite::Result<i64> { db.query_row("SELECT COUNT(*) FROM augment_slot_types WHERE variant IN (?1, ?2)", ["blue", "green"], |row| row.get(0)) }"#)],
            ),
            (
                "family compared with eq",
                &[("copied.rs", r#"fn copied(row: serde_json::Value) -> bool { row["family"].as_str().eq(&Some("crafting")) }"#)],
            ),
            (
                "join split across a helper function",
                &[("copied.rs", r#"fn base() -> &'static str { "SELECT socket.item_id FROM item_augment_slots socket" } fn copied() -> String { format!("{} JOIN socket_options choice ON choice.set_id=socket.option_set_id", base()) }"#)],
            ),
            (
                "join split across two files",
                &[
                    ("a.rs", r#"pub(crate) const BASE: &str = "SELECT socket.item_id FROM item_augment_slots socket";"#),
                    ("b.rs", r#"fn copied() -> String { format!("{} JOIN augment_slots fits ON fits.slot_id=socket.slot_id", super::a::BASE) }"#),
                ],
            ),
            (
                "choices of reachable slots",
                &[("copied.rs", r#"const SQL: &str = "SELECT reach.item_id, fits.augment_id FROM item_reachable_slot_types reach JOIN augment_slots fits ON fits.slot_id=reach.slot_id";"#)],
            ),
            (
                "production code after a cfg(test) item",
                &[("copied.rs", "#[cfg(test)]\nfn helper() {}\nfn copied() -> &'static str { \"SELECT id FROM augment_slot_types WHERE family='standard'\" }")],
            ),
        ];
        let mut accepted = Vec::new();
        for (name, files) in cases {
            let root = tempfile::tempdir().unwrap();
            for (file, source) in *files {
                std::fs::write(root.path().join(file), source).unwrap();
            }
            match deny_separate_slot_choice_readers(root.path()) {
                Ok(()) => {
                    println!("ACCEPTED: {name}");
                    accepted.push(*name);
                }
                Err(error) => println!("REJECTED: {name}: {}", error.to_string().lines().next().unwrap_or_default()),
            }
        }
        assert!(accepted.is_empty(), "slot ownership bypasses accepted: {accepted:?}");
    }

    #[test]
    fn slot_guards_scan_production_after_balanced_test_modules() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("reader.rs");
        let tests = r#"#[cfg(test)] mod tests { fn probe() { let _ = "SELECT * FROM item_reachable_slot_types JOIN augment_slots ON 1 WHERE variant='blue'"; if true {} } }"#;
        let reads_kind = r#"fn kind() -> &'static str { "SELECT kind FROM slot_type_kinds" }"#;
        for module in ["tests", "vocabulary_filter_tests"] {
            let tests = tests.replace("mod tests", &format!("mod {module}"));
            std::fs::write(&source, format!("{tests}\n{reads_kind}")).unwrap();
            deny_separate_slot_choice_readers(root.path()).unwrap();
        }
        std::fs::write(
            &source,
            format!("{tests}\nfn production() -> &'static str {{ \"SELECT variant FROM augment_slot_types\" }}"),
        )
        .unwrap();
        assert!(deny_separate_slot_choice_readers(root.path()).is_err(), "production after mod tests must be checked");
    }

    #[test]
    fn api_slot_readers_use_the_declared_paths_and_kinds() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ddo-api/src");
        deny_separate_slot_choice_readers(&root).unwrap();
    }

    #[test]
    fn slot_type_classification_has_no_api_copy() {
        let root = tempfile::tempdir().unwrap();
        let copied = root.path().join("copied.rs");
        let mut accepted = Vec::new();
        for source in [
            r#"const SQL: &str = "SELECT id FROM augment_slot_types WHERE family='standard'";"#,
            r#"const SQL: &str = "SELECT id FROM augment_slot_types WHERE is_rolled_on_drop";"#,
            r#"fn copied(row: serde_json::Value) -> bool { row["family"] == "standard" }"#,
            r#"fn copied(row: serde_json::Value) -> bool { ["blue", "green", "red"].contains(&row["variant"].as_str().unwrap()) }"#,
            r#"fn copied() -> String { format!("SELECT id FROM augment_slot_types WHERE variant IN ({})", "'blue','green','red'") }"#,
            r#"fn copied(row: serde_json::Value) -> bool { let label = row["variant"].as_str().unwrap(); ["blue", "green", "red"].contains(&label) }"#,
            r#"fn copied(row: Slot) -> bool { let label = row.variant; match label.as_str() { "blue" | "green" | "red" => true, _ => false } }"#,
        ] {
            std::fs::write(&copied, source).unwrap();
            match deny_separate_slot_choice_readers(root.path()) {
                Ok(()) => accepted.push(source),
                Err(error) => assert!(
                    error.to_string().contains("copied.rs:1") && error.to_string().contains("read slot kinds through"),
                    "{error}"
                ),
            }
        }
        assert!(accepted.is_empty(), "classification bypasses accepted: {accepted:?}");
    }

    #[test]
    fn constructed_socket_choice_joins_have_one_api_owner() {
        let root = tempfile::tempdir().unwrap();
        let copied = root.path().join("copied.rs");
        let mut accepted = Vec::new();
        for source in [
            r#"fn copied() -> String { ["SELECT socket.item_id FROM item_augment_slots socket ", "JOIN augment_slots fits ON fits.slot_id=socket.slot_id"].concat() }"#,
            r#"fn copied() -> String { let table = "augment_slots"; format!("SELECT socket.item_id FROM item_augment_slots socket JOIN {table} fits ON fits.slot_id=socket.slot_id") }"#,
            r#"const CHOICE_TABLE: &str = "augment_slots"; fn copied() -> String { format!("SELECT item_id FROM item_augment_slots JOIN {} ON 1", CHOICE_TABLE) }"#,
            r#"fn copied() -> String { ["SELECT item_id FROM item_augment_", "slots JOIN augment_slots ON 1"].concat() }"#,
        ] {
            std::fs::write(&copied, source).unwrap();
            match deny_separate_slot_choice_readers(root.path()) {
                Ok(()) => accepted.push(source),
                Err(error) => assert!(error.to_string().contains("read socket choices through"), "{error}"),
            }
        }
        assert!(accepted.is_empty(), "constructed choice bypasses accepted: {accepted:?}");
    }

    #[test]
    fn socket_choice_joins_have_one_api_owner() {
        let root = tempfile::tempdir().unwrap();
        let owner = root.path().join("routes/v1/items/slot_choices.rs");
        std::fs::create_dir_all(owner.parent().unwrap()).unwrap();
        let copied = root.path().join("copied.rs");
        for sql in [
            "SELECT socket.sort_order FROM item_augment_slots socket JOIN augment_slot_types slot ON slot.id=socket.slot_id",
            "SELECT socket.item_id FROM item_augment_slots socket JOIN items item ON item.id=socket.item_id",
            "SELECT socket.option_set_id FROM item_augment_slots socket LEFT JOIN socket_option_sets options ON options.id=socket.option_set_id",
        ] {
            std::fs::write(&copied, format!("const SQL: &str = {sql:?};")).unwrap();
            deny_separate_slot_choice_readers(root.path()).unwrap();
        }
        std::fs::remove_file(&copied).unwrap();
        for table in [
            "augment_slots",
            "crafting_recipe_groups",
            "crafting_recipes",
            "crafting_recipe_augments",
            "crafting_recipe_set_options",
            "socket_options",
        ] {
            let sql = format!("SELECT socket.item_id FROM item_augment_slots socket JOIN {table} choice ON 1");
            let declaration = format!("const SQL: &str = {sql:?};");
            std::fs::write(&owner, &declaration).unwrap();
            deny_separate_slot_choice_readers(root.path()).unwrap();
            std::fs::write(&copied, &declaration).unwrap();
            let error = deny_separate_slot_choice_readers(root.path()).unwrap_err().to_string();
            assert!(error.contains("copied.rs:1") && error.contains("slot_choices.rs"), "{table}: {error}");
            std::fs::remove_file(&copied).unwrap();
        }
    }

    #[test]
    fn ingredient_use_queries_belong_to_the_model() {
        let folder = tempfile::tempdir().unwrap();
        let copied = folder.path().join("copied.rs");
        let source = format!("const QUERY: &str = r#\"{}\"#;", ddo_model::schema::CRAFTING_INGREDIENT_USES);
        std::fs::write(&copied, &source).unwrap();
        let error = deny_copied_ingredient_uses(&[folder.path()]).unwrap_err().to_string();
        assert!(error.contains("copied.rs:") && error.contains("CRAFTING_INGREDIENT_USES"), "{error}");
        std::fs::remove_file(copied).unwrap();
        let declaring = folder.path().join("ddo-model/src/schema.rs");
        std::fs::create_dir_all(declaring.parent().unwrap()).unwrap();
        std::fs::write(declaring, source).unwrap();
        deny_copied_ingredient_uses(&[folder.path()]).unwrap();
    }

    #[test]
    fn test_file_lookups_require_exact_paths() {
        let folder = tempfile::tempdir().unwrap();
        let test_root = folder.path().join("tests");
        std::fs::create_dir_all(&test_root).unwrap();
        let path = test_root.join("lookup.rs");
        let mut missed = Vec::new();
        for expression in [
            "walk.find(|entry| entry.file_name() == name)",
            "walk.find(|entry| name == entry.file_name())",
            "walk.find(|entry| { entry.file_name().to_str() == Some(name) })",
            "walk.find(|entry| entry.path().file_stem().is_some_and(|stem| stem == name))",
            "walk.find_map(|entry| (entry.file_name() == name).then(|| entry.path()))",
            "walk.rfind(|entry| entry.file_name() == name)",
            r#"walk.find(|entry| entry.path().ends_with("item.toml"))"#,
            "walk.filter(|entry| entry.file_name() == name).collect::<Vec<_>>()[0]",
            "walk.filter(|entry| entry.file_name() == name).take(1)",
            "walk.skip_while(|entry| entry.file_name() != name).next()",
            "walk.position(|entry| entry.file_name() == name)",
            "walk.filter(|entry| entry.file_name() == name).next()",
            "walk.filter_map(|entry| (entry.file_name() == name).then_some(entry)).next()",
            "walk\n.find(\n|entry| entry\n.file_name() == name\n)",
        ] {
            std::fs::write(&path, format!("fn input() {{\n{expression}\n}}\n")).unwrap();
            match deny_test_file_basename_lookups(&[folder.path()]) {
                Ok(()) => missed.push(expression),
                Err(error) => {
                    let message = error.to_string();
                    assert!(message.contains("lookup.rs:") && message.contains("join the exact path"), "{message}");
                }
            }
        }
        assert!(missed.is_empty(), "unreported basename lookups:\n{}", missed.join("\n"));
        for expression in [
            "root.join(\"packs/shared/gear/item.toml\")",
            "walk.filter(|entry| entry.file_name() != excluded).collect::<Vec<_>>()",
            "walk.map(|entry| entry.file_name()).collect::<Vec<_>>()",
            "rows.find(|row| row.file_name == name)",
            "walk.find(|entry| entry.path() == expected_path)",
            r#"walk.find(|entry| entry.path().ends_with("gear/item.toml"))"#,
            "r#\"walk.find(|entry| entry.file_name() == name)\"#",
        ] {
            std::fs::write(&path, format!("fn input() {{ {expression} }}")).unwrap();
            deny_test_file_basename_lookups(&[folder.path()]).unwrap();
        }
        std::fs::remove_file(path).unwrap();
        let unit_path = folder.path().join("unit.rs");
        let lookup = "fn input() { walk.find(|entry| entry.file_name() == name); }";
        std::fs::write(&unit_path, lookup).unwrap();
        deny_test_file_basename_lookups(&[folder.path()]).unwrap();
        std::fs::write(&unit_path, format!("#[cfg(test)]\nmod tests {{ {lookup} }}")).unwrap();
        assert!(deny_test_file_basename_lookups(&[folder.path()]).unwrap_err().to_string().contains("unit.rs:2"));
    }

    #[test]
    fn checkout_ancestors_do_not_make_production_files_tests() {
        let folder = tempfile::tempdir().unwrap();
        let crate_root = folder.path().join("tests/project");
        std::fs::create_dir_all(crate_root.join("src")).unwrap();
        std::fs::write(crate_root.join("src/lib.rs"), "fn input() { walk.find(|entry| entry.file_name() == name); }")
            .unwrap();
        deny_test_file_basename_lookups(&[&crate_root]).unwrap();
    }

    #[test]
    fn declared_test_modules_are_scanned_without_repeating_the_attribute() {
        let folder = tempfile::tempdir().unwrap();
        let module_root = folder.path().join("src/delta");
        std::fs::create_dir_all(&module_root).unwrap();
        std::fs::write(module_root.join("mod.rs"), "#[cfg(test)] mod tests;\n#[cfg(test)] mod merge_tests;").unwrap();
        for module in ["tests", "merge_tests"] {
            std::fs::write(
                module_root.join(format!("{module}.rs")),
                "fn input() { walk.find(|entry| entry.file_name() == name); }",
            )
            .unwrap();
        }
        let error = deny_test_file_basename_lookups(&[folder.path()]).unwrap_err().to_string();
        assert!(error.contains("delta/tests.rs:1") && error.contains("delta/merge_tests.rs:1"), "{error}");
    }

    #[test]
    fn test_records_are_excluded_from_the_registry_lint() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("schemas.rs"), "declared_records! {}").unwrap();
        std::fs::write(folder.path().join("mod.rs"), "#[cfg(test)] mod examples;").unwrap();
        std::fs::write(folder.path().join("examples.rs"), "database_record! { pub struct Example in \"things\" {} }")
            .unwrap();
        deny_unlisted_records(folder.path()).unwrap();
    }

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
    fn annotation_columns_must_come_from_declarations() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("annotations.rs");
        for table in ANNOTATION_TABLES {
            for sql in [
                format!("INSERT INTO {table} (name, field) VALUES (?1, ?2)"),
                format!("SELECT name, field FROM {table}"),
            ] {
                std::fs::write(&path, format!("fn insert_annotation() {{ db.prepare({sql:?}); }}")).unwrap();
                let error = deny_generic_file_mappers(folder.path()).unwrap_err().to_string();
                assert!(error.contains(table) && error.contains("annotations.rs:1"), "{error}");
            }
        }
    }

    #[test]
    fn annotation_table_names_come_from_their_declarations() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("layout.rs");
        for table in DECLARED_ANNOTATION_TABLES {
            std::fs::write(&path, format!("fn path() {{ let table = {table:?}; }}\n")).unwrap();
            let error = deny_annotation_table_literals(folder.path()).unwrap_err().to_string();
            assert!(error.contains("layout.rs:1") && error.contains(table), "{error}");
        }
        std::fs::write(&path, format!("struct Entry in {:?} {{}}\n", Citation::TABLE)).unwrap();
        deny_annotation_table_literals(folder.path()).unwrap();
    }

    #[test]
    fn a_citation_field_is_read_only_by_the_annotation_module() {
        let folder = tempfile::tempdir().unwrap();
        let wiki = folder.path().join("wiki");
        std::fs::create_dir_all(&wiki).unwrap();
        let reader = wiki.join("database.rs");
        for sql in [
            "SELECT c.url FROM citations c WHERE c.field = 'description'",
            "SELECT url FROM citations WHERE field = 'description'",
            "SELECT d.id FROM descriptions d JOIN citations AS owner ON owner.owner_id = d.id WHERE owner.field <> ''",
            "SELECT citations.field FROM citations",
        ] {
            std::fs::write(&reader, format!("fn read_descriptions() {{ db.prepare({sql:?}); }}\n")).unwrap();
            let error = deny_citation_field_reads(&[folder.path()]).unwrap_err().to_string();
            assert!(error.contains("database.rs:1") && error.contains("citation"), "{sql}: {error}");
        }
        for sql in [
            "SELECT url FROM citations WHERE owner_id = 1",
            "SELECT field FROM corrections WHERE name = ''",
            "SELECT c.url FROM citations c JOIN corrections k ON k.name = c.url WHERE k.field = 'description'",
            "INSERT INTO citations (owner_id, field) VALUES (1, '')",
        ] {
            std::fs::write(&reader, format!("fn read_descriptions() {{ db.prepare({sql:?}); }}\n")).unwrap();
            deny_citation_field_reads(&[folder.path()]).unwrap_or_else(|error| panic!("{sql}: {error}"));
        }
        std::fs::create_dir_all(folder.path().join("tree")).unwrap();
        std::fs::write(
            folder.path().join("tree/annotations.rs"),
            "fn read() { db.prepare(\"SELECT c.field FROM citations c\"); }\n",
        )
        .unwrap();
        std::fs::write(&reader, "fn read_descriptions() {}\n#[cfg(test)]\nmod tests { fn t() { db.prepare(\"SELECT field FROM citations\"); } }\n").unwrap();
        deny_citation_field_reads(&[folder.path()]).unwrap();
    }

    #[test]
    fn a_record_missing_from_the_registry_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("schemas.rs"), "declared_records! {\n    super::kinds::Listed,\n}\n")
            .unwrap();
        std::fs::write(
            folder.path().join("kind.rs"),
            "database_record! {\n    pub struct Listed in \"things\" {}\n}\ndatabase_record! {\n    pub struct Forgotten in \"things\" {}\n}\n",
        )
        .unwrap();
        let error = deny_unlisted_records(folder.path()).unwrap_err().to_string();
        assert!(error.contains("Forgotten") && !error.contains("Listed"), "{error}");
    }

    #[test]
    fn retired_mapper_identifiers_fail_with_file_and_line() {
        let folder = tempfile::tempdir().unwrap();
        for identifier in [
            "HydratedEntity",
            "ModifierRow",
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
            let error = deny_generic_file_mappers(folder.path()).unwrap_err().to_string();
            assert!(error.contains("mapping.rs:2"), "{error}");
            assert!(error.contains(identifier), "{error}");
        }
    }

    #[test]
    fn untyped_catalog_reading_stays_at_the_schema_boundary() {
        let folder = tempfile::tempdir().unwrap();
        let boundary = folder.path().join("schemas/catalog.rs");
        std::fs::create_dir_all(boundary.parent().unwrap()).unwrap();
        let source = "fn inspect_file(document: toml::Value) {}\n";
        std::fs::write(&boundary, source).unwrap();
        deny_generic_file_mappers(folder.path()).unwrap();
        std::fs::write(folder.path().join("catalog.rs"), source).unwrap();
        assert!(deny_generic_file_mappers(folder.path()).unwrap_err().to_string().contains("catalog.rs:1"));
    }

    #[test]
    fn renamed_untyped_export_mapping_fails() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("export.rs");
        std::fs::write(&path, "fn renamed_mapper() { let fields = toml::Value::try_from(record); }\n").unwrap();
        assert!(deny_generic_file_mappers(folder.path()).unwrap_err().to_string().contains("export.rs:1"));
    }

    #[test]
    fn retired_names_in_strings_are_not_mapping_code() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("message.rs"), "const MESSAGE: &str = \"HydratedEntity\";\n").unwrap();
        deny_generic_file_mappers(folder.path()).unwrap();
    }
}
