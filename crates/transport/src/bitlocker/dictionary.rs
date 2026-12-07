use crate::{proto::meow::bitlocker::v1 as wire, CommandError};
use domain::bitlocker::{
    BitLockerDictionaryAttack, BitLockerDictionaryBackend, BitLockerDictionaryPhase,
};
use prost::Message;

pub fn backend(value: i32) -> Result<BitLockerDictionaryBackend, CommandError> {
    match wire::DictionaryBackend::try_from(value) {
        Ok(wire::DictionaryBackend::Cpu) => Ok(BitLockerDictionaryBackend::Cpu),
        Ok(wire::DictionaryBackend::Gpu) => Ok(BitLockerDictionaryBackend::Gpu),
        _ => Err(CommandError::invalid_input("dictionary backend is invalid")),
    }
}

fn attack(value: BitLockerDictionaryAttack) -> Result<wire::DictionaryAttack, CommandError> {
    Ok(wire::DictionaryAttack {
        binding: Some(
            crate::binding::to_proto(&value.binding)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        partition_index: value.partition_index,
        task_id: value.task_id,
        phase: match value.phase {
            BitLockerDictionaryPhase::Queued => wire::DictionaryPhase::Queued,
            BitLockerDictionaryPhase::Running => wire::DictionaryPhase::Running,
            BitLockerDictionaryPhase::Cancelling => wire::DictionaryPhase::Cancelling,
            BitLockerDictionaryPhase::Found => wire::DictionaryPhase::Found,
            BitLockerDictionaryPhase::Exhausted => wire::DictionaryPhase::Exhausted,
            BitLockerDictionaryPhase::Cancelled => wire::DictionaryPhase::Cancelled,
            BitLockerDictionaryPhase::Failed => wire::DictionaryPhase::Failed,
        } as i32,
        backend: match value.backend {
            BitLockerDictionaryBackend::Cpu => wire::DictionaryBackend::Cpu,
            BitLockerDictionaryBackend::Gpu => wire::DictionaryBackend::Gpu,
        } as i32,
        tested_candidates: value.tested_candidates,
        bytes_processed: value.bytes_processed,
        total_bytes: value.total_bytes,
        error: value.error,
    })
}

pub fn response(result: Result<BitLockerDictionaryAttack, CommandError>) -> Vec<u8> {
    use wire::dictionary_response::Result;
    wire::DictionaryResponse {
        result: Some(match result.and_then(attack) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn optional_response(
    result: Result<Option<BitLockerDictionaryAttack>, CommandError>,
) -> Vec<u8> {
    use wire::dictionary_optional_response::Result;
    wire::DictionaryOptionalResponse {
        result: Some(
            match result.and_then(|value| value.map(attack).transpose()) {
                Ok(value) => Result::Value(wire::DictionaryOptional { value }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

pub fn cancel_response(result: Result<bool, CommandError>) -> Vec<u8> {
    use wire::dictionary_cancel_response::Result;
    wire::DictionaryCancelResponse {
        result: Some(match result {
            Ok(cancelled) => Result::Value(wire::DictionaryCancelResult { cancelled }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
