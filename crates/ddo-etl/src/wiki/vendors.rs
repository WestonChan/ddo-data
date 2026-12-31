use super::VendorPrice;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiVendor {
    pub name: String,
    pub wiki_url: String,
    pub location: Option<String>,
    pub quest: Option<String>,
    pub event: Option<String>,
    pub pack: Option<String>,
    pub items: Vec<VendorItem>,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorItem {
    pub name: String,
    pub price: Vec<VendorPrice>,
    pub unconfirmed_price_from: Option<String>,
    pub file_name: String,
}
