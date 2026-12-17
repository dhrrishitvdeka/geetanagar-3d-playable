use crate::state::GameState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEffect {
    None,
    StaminaFillAndSpeedBuff(u32),
    StaminaFillAndStaminaBuff(u32),
    StaminaFill,
    StaminaEat(u8), // tenths of 1.0 (e.g. 5 => 0.5)
    Newspaper,
    Wearable,
}

#[derive(Debug, Clone, Copy)]
pub struct ItemDef {
    pub id: &'static str,
    pub name: &'static str,
    pub price: i32,
    pub desc: &'static str,
    pub hint: Option<&'static str>,
    pub effect: ItemEffect,
}

pub const ITEMS: &[ItemDef] = &[
    ItemDef {
        id: "lal_sah",
        name: "Lal sah",
        price: 10,
        desc: "Red tea, hot and strong. Full stamina and a short burst of speed.",
        hint: None,
        effect: ItemEffect::StaminaFillAndSpeedBuff(60),
    },
    ItemDef {
        id: "doodh_sah",
        name: "Doodh sah",
        price: 15,
        desc: "Milky sweet tea. Full stamina, and you tire slowly for a while.",
        hint: None,
        effect: ItemEffect::StaminaFillAndStaminaBuff(90),
    },
    ItemDef {
        id: "samosa",
        name: "Samosa",
        price: 15,
        desc: "Crisp, spicy and still hot. A good bite of stamina.",
        hint: None,
        effect: ItemEffect::StaminaEat(5),
    },
    ItemDef {
        id: "pitha",
        name: "Til pitha",
        price: 20,
        desc: "Sesame and jaggery rolled in rice flour. Sweet and filling.",
        hint: None,
        effect: ItemEffect::StaminaEat(4),
    },
    ItemDef {
        id: "jalebi",
        name: "Jalebi",
        price: 20,
        desc: "Orange spirals dipped in syrup. A quick sugar boost.",
        hint: None,
        effect: ItemEffect::StaminaEat(3),
    },
    ItemDef {
        id: "water",
        name: "Water bottle",
        price: 10,
        desc: "Cold drinking water. Full stamina.",
        hint: None,
        effect: ItemEffect::StaminaFill,
    },
    ItemDef {
        id: "banana",
        name: "Banana",
        price: 5,
        desc: "A small ripe banana. Cows like them too.",
        hint: None,
        effect: ItemEffect::StaminaEat(2),
    },
    ItemDef {
        id: "biscuits",
        name: "Biscuits",
        price: 10,
        desc: "A packet of glucose biscuits. Dogs will follow you for these.",
        hint: Some("Better to keep these for a hungry dog."),
        effect: ItemEffect::None,
    },
    ItemDef {
        id: "marigold",
        name: "Marigold garland",
        price: 20,
        desc: "A fresh orange garland for a puja.",
        hint: Some("Keep it for the puja."),
        effect: ItemEffect::None,
    },
    ItemDef {
        id: "newspaper",
        name: "Newspaper",
        price: 5,
        desc: "Today's paper. Light local reading.",
        hint: None,
        effect: ItemEffect::Newspaper,
    },
    ItemDef {
        id: "thali",
        name: "Fish thali",
        price: 60,
        desc: "Rice, dal, aloo pitika and masor tenga. Full stamina and long endurance.",
        hint: None,
        effect: ItemEffect::StaminaFillAndStaminaBuff(240),
    },
    ItemDef {
        id: "cake",
        name: "Cake slice",
        price: 25,
        desc: "A soft slice of sponge cake with cream on top.",
        hint: None,
        effect: ItemEffect::StaminaEat(4),
    },
    ItemDef {
        id: "gamosa",
        name: "Gamosa",
        price: 40,
        desc: "Traditional red-and-white handwoven cotton scarf.",
        hint: None,
        effect: ItemEffect::Wearable,
    },
    ItemDef {
        id: "mekhela_sador",
        name: "Mekhela sador",
        price: 180,
        desc: "Golden muga silk woven with red motifs at the border. Made for Bihu.",
        hint: None,
        effect: ItemEffect::Wearable,
    },
    ItemDef {
        id: "mekhela_muga",
        name: "Muga mekhela sador",
        price: 180,
        desc: "Golden muga silk woven with red motifs at the border, with a maroon blouse.",
        hint: None,
        effect: ItemEffect::Wearable,
    },
    ItemDef {
        id: "mekhela_pat",
        name: "Pat mekhela sador",
        price: 150,
        desc: "Ivory pat silk with green and red woven borders, and a green blouse.",
        hint: None,
        effect: ItemEffect::Wearable,
    },
    ItemDef {
        id: "dhoti_kurta",
        name: "Dhoti, kurta and japi",
        price: 120,
        desc: "A cream kurta, a white dhoti, a gamosa round the neck and a japi hat.",
        hint: None,
        effect: ItemEffect::Wearable,
    },
    ItemDef {
        id: "cash_bag",
        name: "Cash bag",
        price: 0,
        desc: "Someone's bag of cash. Handle with care.",
        hint: Some("This is not yours to open."),
        effect: ItemEffect::None,
    },
    ItemDef {
        id: "parcel",
        name: "Parcel",
        price: 0,
        desc: "A wrapped parcel waiting at somebody's door.",
        hint: Some("Deliver it to the address."),
        effect: ItemEffect::None,
    },
];

pub const HEADLINES: &[&str] = &[
    "Bihu committees start dhol rehearsals in every neighbourhood",
    "Waterlogging warning for low-lying lanes after tonight's rain",
    "Assam win a last-over thriller in the Ranji match",
    "New city bus route will link Hatigarh with Paltan Bazaar",
    "Til pitha and jalebi sellers expect a busy week before Bihu",
    "Gamosa weavers' fair opens, with demonstrations at the looms",
    "Morning mist over the Brahmaputra; carry a light jacket",
    "Local boys' football academy lifts the district under-14 cup",
    "Residents ask for a speed breaker near the Children's Park",
    "Tea prices steady, says the Guwahati auction centre",
];

#[derive(Debug, Clone, Copy)]
pub struct ShopDef {
    pub id: &'static str,
    pub name: &'static str,
    pub owner: &'static str,
    pub items: &'static [&'static str],
}

pub const SHOPS: &[ShopDef] = &[
    ShopDef {
        id: "tea_stall",
        name: "Bina's Tea Stall",
        owner: "Bina Baideu",
        items: &["lal_sah", "doodh_sah", "pitha", "biscuits"],
    },
    ShopDef {
        id: "pan_tea",
        name: "Pan & Tea",
        owner: "Khagen Da",
        items: &["lal_sah", "water", "newspaper"],
    },
    ShopDef {
        id: "store",
        name: "Mamoni's Store",
        owner: "Mamoni",
        items: &["biscuits", "water", "newspaper", "banana"],
    },
    ShopDef {
        id: "snacks",
        name: "Snacks Corner",
        owner: "Rupa Khuri",
        items: &["samosa", "jalebi", "pitha"],
    },
    ShopDef {
        id: "fruits",
        name: "Hari's Fruit Stall",
        owner: "Hari",
        items: &["banana", "water"],
    },
    ShopDef {
        id: "flower_cart",
        name: "Flower Cart",
        owner: "Jonali",
        items: &["marigold"],
    },
    ShopDef {
        id: "hatigarh_kiosk",
        name: "Hatigarh Kiosk",
        owner: "the kiosk owner",
        items: &["biscuits", "water", "newspaper"],
    },
    ShopDef {
        id: "sweets",
        name: "Hatigarh Sweet Stall",
        owner: "the sweet seller",
        items: &["jalebi", "pitha"],
    },
    ShopDef {
        id: "dresses",
        name: "New Assam Dresses",
        owner: "the shopkeeper",
        items: &["mekhela_muga", "mekhela_pat", "dhoti_kurta", "gamosa"],
    },
    ShopDef {
        id: "sweet_shop",
        name: "Sharma Sweets",
        owner: "the shopkeeper",
        items: &["pitha", "jalebi", "samosa"],
    },
    ShopDef {
        id: "tea_shop",
        name: "Assam Tea Stall",
        owner: "the shopkeeper",
        items: &["lal_sah", "doodh_sah", "samosa"],
    },
    ShopDef {
        id: "grocery",
        name: "General Store",
        owner: "the shopkeeper",
        items: &["biscuits", "water", "banana"],
    },
    ShopDef {
        id: "books",
        name: "Pathak Book Stall",
        owner: "the shopkeeper",
        items: &["newspaper"],
    },
    ShopDef {
        id: "fruit_shop",
        name: "Fresh Fruits",
        owner: "the shopkeeper",
        items: &["banana", "water"],
    },
    ShopDef {
        id: "bakery",
        name: "Bakery & Cakes",
        owner: "the shopkeeper",
        items: &["cake", "biscuits"],
    },
    ShopDef {
        id: "hotel",
        name: "Hotel",
        owner: "the cook",
        items: &["thali", "lal_sah"],
    },
];

pub fn find_item(id: &str) -> Option<&'static ItemDef> {
    ITEMS.iter().find(|it| it.id == id)
}

pub fn find_shop(id: &str) -> Option<&'static ShopDef> {
    SHOPS.iter().find(|s| s.id == id)
}

pub fn is_bihu_outfit(id: &str) -> bool {
    matches!(
        id,
        "mekhela_sador" | "mekhela_muga" | "mekhela_pat" | "dhoti_kurta"
    )
}

pub fn discount_for_friend_level(level: u8) -> f32 {
    match level {
        2 => 0.10,
        3 => 0.20,
        _ => 0.0,
    }
}

pub fn discounted_price(base_price: i32, discount: f32) -> i32 {
    ((base_price as f32 * (1.0 - discount)).round() as i32).max(1)
}

#[derive(Debug, Clone)]
pub struct ShopItemListing {
    pub id: String,
    pub name: String,
    pub price: i32,
    pub desc: String,
}

#[derive(Debug, Clone)]
pub struct ShopSession {
    pub shop_id: String,
    pub title: String,
    pub subtitle: String,
    pub items: Vec<ShopItemListing>,
}

impl ShopSession {
    pub fn open(shop_id: &str, owner_override: Option<&str>, title_override: Option<&str>, discount: f32) -> Option<Self> {
        let shop = find_shop(shop_id)?;
        let owner = owner_override.unwrap_or(shop.owner);
        let title = title_override.unwrap_or(shop.name).to_string();
        let subtitle = if discount > 0.0 {
            format!(
                "Run by {}, who gives you {}% off as a friend",
                owner,
                (discount * 100.0).round() as i32
            )
        } else {
            format!("Run by {}", owner)
        };
        let items = shop
            .items
            .iter()
            .filter_map(|&id| find_item(id))
            .map(|it| ShopItemListing {
                id: it.id.to_string(),
                name: it.name.to_string(),
                price: discounted_price(it.price, discount),
                desc: it.desc.to_string(),
            })
            .collect();
        Some(Self {
            shop_id: shop_id.to_string(),
            title,
            subtitle,
            items,
        })
    }
}

pub fn use_item(state: &mut GameState, stamina: &mut f32, id: &str, headline_seed: usize) -> Result<String, String> {
    let Some(it) = find_item(id) else {
        return Err("Unknown item.".to_string());
    };
    if it.effect == ItemEffect::Wearable {
        if !state.has_item(id, 1) {
            return Err("You do not have that.".to_string());
        }
        if state.wear.as_deref() == Some(id) {
            state.wear = None;
            return Ok(format!("You take off the {}.", it.name.to_lowercase()));
        } else {
            state.wear = Some(id.to_string());
            return Ok(format!("You put on the {}.", it.name.to_lowercase()));
        }
    }
    if it.effect == ItemEffect::None {
        return Err(it.hint.unwrap_or("Cannot use this right now.").to_string());
    }
    if !state.remove_item(id, 1) {
        return Err("You do not have any left.".to_string());
    }
    let msg = match it.effect {
        ItemEffect::StaminaFillAndSpeedBuff(secs) => {
            *stamina = 1.0;
            state.add_buff("speed", secs as f32);
            format!("The {} wakes you up. You feel quick on your feet.", it.name.to_lowercase())
        }
        ItemEffect::StaminaFillAndStaminaBuff(secs) => {
            *stamina = 1.0;
            state.add_buff("stamina", secs as f32);
            format!("Warm {}. You feel like you could walk all day.", it.name.to_lowercase())
        }
        ItemEffect::StaminaFill => {
            *stamina = 1.0;
            "Cold water. Much better.".to_string()
        }
        ItemEffect::StaminaEat(tenths) => {
            *stamina = (*stamina + tenths as f32 * 0.1).min(1.0);
            format!("The {} hits the spot.", it.name.to_lowercase())
        }
        ItemEffect::Newspaper => {
            let line = HEADLINES[headline_seed % HEADLINES.len()];
            format!("Headline: {}", line)
        }
        ItemEffect::None | ItemEffect::Wearable => unreachable!(),
    };
    Ok(msg)
}
