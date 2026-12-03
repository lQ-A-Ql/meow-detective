use super::PstReader;
use crate::header::PAGE_SIZE;
use crate::props::{
    find_prop_filetime, find_prop_string, find_prop_string_array, parse_property_context,
    PropValue, PropertyContext,
};
use chrono::{DateTime, Utc};
use std::collections::BTreeMap;

impl PstReader {
    pub(crate) fn read_subnode_block(&self, nid: u32) -> Option<&[u8]> {
        let entry = self.nbt_cache.get(&nid)?;
        let bid = if entry.bid_sub != 0 {
            entry.bid_sub
        } else {
            entry.bid_data
        };
        if bid == 0 {
            return None;
        }
        let offset = self.bid_to_file_offset(bid);
        let end = (offset + PAGE_SIZE).min(self.data.len());
        self.data.get(offset..end)
    }

    pub(super) fn get_property_string(&self, nid: u32, tag: u16) -> Option<String> {
        find_prop_string(&self.property_context(nid)?, tag)
    }

    pub(super) fn get_property_filetime(&self, nid: u32, tag: u16) -> Option<DateTime<Utc>> {
        find_prop_filetime(&self.property_context(nid)?, tag)
    }

    pub(super) fn get_property_string_array(&self, nid: u32, tag: u16) -> Option<Vec<String>> {
        find_prop_string_array(&self.property_context(nid)?, tag)
    }

    pub(crate) fn parse_property_context(&self, data: &[u8]) -> BTreeMap<u32, PropValue> {
        parse_property_context(data)
    }

    pub(super) fn property_context(&self, nid: u32) -> Option<PropertyContext> {
        Some(parse_property_context(self.read_subnode_block(nid)?))
    }
}
