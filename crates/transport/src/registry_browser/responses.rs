use crate::{proto::meow::registry::browser::v1 as wire, CommandError};
use domain::registry_browser as model;
use prost::Message;

pub fn hives(result: Result<model::RegistryHivePage, CommandError>) -> Vec<u8> {
    use wire::list_hives_response::Result;
    wire::ListHivesResponse {
        result: Some(match result.and_then(super::types::hive_page) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn session(result: Result<model::RegistryHiveSession, CommandError>) -> Vec<u8> {
    use wire::open_hive_response::Result;
    wire::OpenHiveResponse {
        result: Some(match result.and_then(super::types::session) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn key(result: Result<model::RegistryKeyMetadata, CommandError>) -> Vec<u8> {
    use wire::resolve_key_response::Result;
    wire::ResolveKeyResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::key(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn subkeys(result: Result<model::RegistrySubkeyPage, CommandError>) -> Vec<u8> {
    use wire::list_subkeys_response::Result;
    wire::ListSubkeysResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::key_page(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn values(result: Result<model::RegistryValuePage, CommandError>) -> Vec<u8> {
    use wire::list_values_response::Result;
    wire::ListValuesResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::value_page(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn range(result: Result<model::RegistryValueRange, CommandError>) -> Vec<u8> {
    use wire::read_value_range_response::Result;
    wire::ReadValueRangeResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::value_range(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn close(result: Result<bool, CommandError>) -> Vec<u8> {
    use wire::close_hive_response::Result;
    wire::CloseHiveResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn search(result: Result<model::RegistrySearchPage, CommandError>) -> Vec<u8> {
    use wire::search_hive_response::Result;
    wire::SearchHiveResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::search_page(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn location(result: Result<model::RegistrySearchLocation, CommandError>) -> Vec<u8> {
    use wire::locate_search_hit_response::Result;
    wire::LocateSearchHitResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::types::search_location(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
