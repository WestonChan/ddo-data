use ddo_etl::map::drop_location::chest_label;
use ddo_etl::map::hand_in::{hand_in_start, names_hand_in, HandIn};

#[test]
fn xml_and_authored_vendor_currencies_agree() {
    assert_eq!(
        include_str!("../data/vendor_currencies.toml"),
        include_str!("../../../data/packs/shared/vendors/currencies.toml")
    );
}

#[test]
fn hand_in_phrases_are_whole_words() {
    for phrase in [
        "turn in",
        "turned in",
        "turn-in",
        "trade with",
        "sells for",
        "sell for",
        "sold by",
        "exchanged",
        "upgrade of",
        "upgraded from",
        "upgraded form of",
        "trader",
    ] {
        assert_eq!(hand_in_start(&format!("Hall, {}!", phrase.to_uppercase())), Some(6));
        assert_eq!(chest_label(&format!(", {phrase} something")), None, "{phrase}");
        assert!(!names_hand_in(&format!("x{phrase}")));
        assert!(!names_hand_in(&format!("{phrase}x")));
    }
    assert!(names_hand_in("Joe Candymaker: The Night Revels Trader"));
    assert!(!names_hand_in("turn inside the gate"));
    assert!(!names_hand_in(""));
}

#[test]
fn hand_ins_keep_the_whole_price_and_the_named_trader() {
    let trade = HandIn::read(
        "The Night Revels, Turn in Cloak of Night (level 16) and 150 Piece of Darkest Chocolate, 40 Pinch of Sinister Cinnamon, 80 Shadowy Caramel at Joe Candymaker"
    ).unwrap();
    assert_eq!(trade.giver, Some("Joe Candymaker"));
    assert!(!trade.is_small_chance);
    assert_eq!(
        trade.things,
        [
            (None, "Cloak of Night (level 16)"),
            (Some(150), "Piece of Darkest Chocolate"),
            (Some(40), "Pinch of Sinister Cinnamon"),
            (Some(80), "Shadowy Caramel")
        ]
    );
    let coins = HandIn::read("Dock Trader, Turn in 500 Silver Doubloon 200 Golden Doubloon").unwrap();
    assert_eq!(coins.things, [(Some(500), "Silver Doubloon"), (Some(200), "Golden Doubloon")]);
    let rare = HandIn::read(
        "The Spawn of Whisperdoom, Turn in Silver Goblet to the Ungurz Lieutenant for a small chance to get it",
    )
    .unwrap();
    assert!(rare.is_small_chance);
    assert_eq!(rare.giver, Some("the Ungurz Lieutenant"));
    assert_eq!(rare.things, [(None, "Silver Goblet")]);
    let common = HandIn::read("Hall, Turn in 1 Ore for a small chancellor").unwrap();
    assert!(!common.is_small_chance);
    let shards = HandIn::read("The Marketplace, TURN IN 10 Planar Shards from The Subterrane").unwrap();
    assert_eq!(shards.giver, None);
    assert_eq!(shards.things, [(Some(10), "Planar Shards")]);
}

#[test]
fn incomplete_hand_ins_never_give_partial_prices() {
    for clause in [
        "",
        "60",
        "and Hat",
        "Hat and",
        "10 Ore and 1",
        "0 Ore",
        "-1 Ore",
        "1 Ore,",
        "2 Ore (level 4",
        "2 Ore [level 4)",
        "1 Ore and and 2 Dust",
        "999999999999999999999 Ore",
        "various ingredients",
        "2 Ore to",
        "2 Ore; and 3 Dust",
        "2 Ore\n and 3 Dust",
    ] {
        assert!(HandIn::read(&format!("Hall, Turn in {clause}")).is_err(), "{clause}");
    }
}
