use crate::bonus_type_wording::{bonus_type_line_word, BonusTypeWording, FIXED_EFFECT_BONUS_TYPES_SQL};

pub const EFFECT_LINE_NAMES_SQL: &str = "COALESCE(a.name, e.name) AS name,
    COALESCE(a.verbose_name_template, e.verbose_name_template, '%b1 ' || e.name || ' +{1}') AS verbose_name_template,
    COALESCE(a.omits_bonus_type, e.omits_bonus_type) AS omits_bonus_type";

pub const EFFECT_LINE_AMOUNTS_AND_TYPES_SQL: &str = "COALESCE(j.value, e.default_value,
        (SELECT MIN(eb.constant) FROM effect_bonuses eb
          WHERE eb.effect_id = e.id AND eb.amount_from = 0
         HAVING COUNT(*) > 0 AND COUNT(eb.constant) = COUNT(*)
            AND COUNT(DISTINCT eb.constant) = 1)) AS template_value,
    COALESCE(j.value2, e.default_value2) AS template_value2,
    home_type.name AS home_bonus_type,
    COALESCE(link_type.name, home_type.name, fixed_type.name) AS bonus_type";

pub fn effect_line_tables_sql(effect_link_table: &str) -> String {
    format!(
        "{effect_link_table} j JOIN effects e ON e.id = j.effect_id
           LEFT JOIN effect_aliases a ON a.effect_id = j.effect_id AND a.name = j.alias
           LEFT JOIN bonus_types link_type ON link_type.id = j.bonus_type_id
           LEFT JOIN bonus_types home_type ON home_type.id = e.home_bonus_type_id
           LEFT JOIN ({FIXED_EFFECT_BONUS_TYPES_SQL}) fixed_type ON fixed_type.effect_id = e.id"
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectLineAmounts {
    pub first: Option<i64>,
    pub second: Option<i64>,
}

impl EffectLineAmounts {
    pub fn fill_template(self, template: &str, bonus_type: &str) -> String {
        let text_of = |amount: Option<i64>, format: fn(i64) -> String| amount.map(format).unwrap_or_default();
        let signed = |number: i64| format!("{number:+}");
        let negative = |number: i64| format!("-{}", number.unsigned_abs());
        let plain = |number: i64| number.to_string();
        template
            .replace("+{1}", &text_of(self.first, signed))
            .replace("+{2}", &text_of(self.second, signed))
            .replace("-{1}", &text_of(self.first, negative))
            .replace("-{2}", &text_of(self.second, negative))
            .replace("{1}", &text_of(self.first, plain))
            .replace("{2}", &text_of(self.second, plain))
            .replace("%b1", bonus_type)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EffectLine<'a> {
    pub name: &'a str,
    pub verbose_name_template: &'a str,
    pub omits_bonus_type: bool,
    pub amounts: EffectLineAmounts,
    pub bonus_type: &'a str,
    pub home_bonus_type: Option<&'a str>,
}

impl EffectLine<'_> {
    pub fn verbose_name(&self) -> String {
        let visible_type =
            bonus_type_line_word(self.bonus_type, self.home_bonus_type, BonusTypeWording::Enchantment).unwrap_or("");
        let has_placeholder =
            ["{1}", "{2}", "%b1"].iter().any(|placeholder| self.verbose_name_template.contains(placeholder));
        let template =
            if !has_placeholder && self.amounts.first.is_some() { self.name } else { self.verbose_name_template };
        let explicit_prefix = template
            .trim_start()
            .strip_prefix("%b1")
            .filter(|suffix| suffix.is_empty() || suffix.starts_with(char::is_whitespace));
        let template = explicit_prefix.map_or(template, str::trim_start);
        let line = text_with_single_spaces(&self.amounts.fill_template(template, visible_type));
        if explicit_prefix.is_some() || (!self.omits_bonus_type && !template.contains("%b1")) {
            type_prefixed_line(line, visible_type)
        } else {
            line
        }
    }
}

pub fn text_with_single_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn type_prefixed_line(line: String, bonus_type: &str) -> String {
    let starts_with_type = line.get(..bonus_type.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(bonus_type))
        && line[bonus_type.len()..].chars().next().is_none_or(|next| !next.is_alphanumeric() && next != '_');
    if bonus_type.is_empty() || starts_with_type {
        line
    } else if line.is_empty() {
        bonus_type.to_string()
    } else {
        format!("{bonus_type} {line}")
    }
}
