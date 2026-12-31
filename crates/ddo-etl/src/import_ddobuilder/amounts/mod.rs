mod known;
mod listed;
pub(super) use known::entries;
pub use known::{Finding, Findings, KnownAmounts};
mod settlement;
pub use settlement::{settle, Outcome};

use crate::build::XmlOwner;
use crate::xml::effect::Effect;
use crate::xml::items::Buff;
use ddo_model::enums::ModifierSource;
use std::path::PathBuf;
use std::sync::Arc;

pub use listed::listed;

#[derive(Debug, Clone)]
pub struct BuffUse {
    pub buff_index: usize,
    pub position: XmlOwner,
    pub buff: Arc<Buff>,
}

#[derive(Debug, Clone)]
pub enum AmountOwner {
    Entity {
        position: XmlOwner,
        name: String,
        occurrence: usize,
    },
    Definition {
        kind: String,
        occurrence: usize,
        uses: Arc<[BuffUse]>,
        definition: Arc<crate::xml::item_buffs::ItemBuffDefinition>,
        active: bool,
    },
}

#[derive(Debug, Clone)]
pub enum AmountField {
    Effect {
        effect: Arc<Effect>,
        kind: String,
        inline_buff: Option<(String, Arc<Buff>)>,
        value_slot: Option<usize>,
        buff_index: Option<usize>,
        effect_index: usize,
        type_index: usize,
        amount_index: usize,
    },
    Value {
        kind: String,
        buff: Arc<Buff>,
        slot: String,
        buff_index: usize,
        value_index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ListedAmount {
    pub path: PathBuf,
    pub owner: AmountOwner,
    pub field: AmountField,
    pub amount: String,
}

pub fn amount_exclusion(source: ModifierSource) -> Option<&'static str> {
    use ModifierSource::*;
    match source {
        Feat | Augment | SetBonusTier | SocketOption | Item => None,
        CraftingRecipeGroup => Some("recipe groups have authored lines only"),
        Filigree => Some("individual filigrees have only modifiers"),
        Clickie => Some("clickies have no effect lines"),
        Enhancement | EnhancementSelection => Some("enhancements and their selections have only modifiers"),
        Spell => Some("spells have no effect lines"),
        Stance => Some("stances have no effect lines"),
        GuildBuff | OptionalBuff => Some("guild and optional buffs have only modifiers"),
        FeatFollowOn | EnhancementFollowOn | EnhancementSelectionFollowOn => Some("follow-on modifiers have no lines"),
        FeatThisAttack | EnhancementThisAttack | EnhancementSelectionThisAttack => {
            Some("this-attack modifiers have no lines")
        }
    }
}
