//! The pre-execution state of a historical transaction.

use {
    crate::error::ReplayError,
    agave_feature_set::FeatureSet,
    mollusk_svm::epoch_stake::EpochStake,
    solana_account::Account,
    solana_clock::Slot,
    solana_message::{
        v0::LoadedAddresses, SanitizedMessage, SanitizedVersionedMessage, SimpleAddressLoader,
        VersionedMessage,
    },
    solana_pubkey::Pubkey,
    solana_transaction_error::TransactionError,
    std::collections::HashSet,
};

/// Everything needed to re-execute a transaction exactly as it was processed
/// on-chain.
///
/// The context is data-only. It can be built by hand, or, with the `ledger`
/// feature, loaded from an Agave ledger directory.
#[derive(Clone, Debug)]
pub struct ReplayContext {
    /// The slot in which the transaction was processed.
    pub slot: Slot,
    /// The transaction's message.
    pub message: VersionedMessage,
    /// The addresses the message loaded from address lookup tables, as
    /// recorded in the transaction's status meta.
    pub loaded_addresses: LoadedAddresses,
    /// The reserved account keys active at `slot`, which are demoted to
    /// read-only regardless of the message header.
    pub reserved_account_keys: HashSet<Pubkey>,
    /// The state of every account visible to the transaction before it was
    /// executed, prior to fee collection.
    ///
    /// This must include every account key of the message, the program data
    /// accounts of any loader-v3 programs, and all sysvar accounts.
    pub accounts: Vec<(Pubkey, Account)>,
    /// The feature set active at `slot`.
    pub feature_set: FeatureSet,
    /// The vote account stakes of the epoch containing `slot`.
    pub epoch_stake: EpochStake,
    /// The fee the transaction paid, which is deducted from the fee payer
    /// before execution.
    pub fee: u64,
    /// The execution result recorded in the ledger.
    pub recorded_status: Result<(), TransactionError>,
}

impl ReplayContext {
    /// Sanitize the message, resolving lookup table addresses from
    /// `loaded_addresses`.
    pub fn sanitized_message(&self) -> Result<SanitizedMessage, ReplayError> {
        self.sanitize_message(&self.reserved_account_keys)
    }

    /// Sanitize the message against the provided reserved account keys.
    pub(crate) fn sanitize_message(
        &self,
        reserved_account_keys: &HashSet<Pubkey>,
    ) -> Result<SanitizedMessage, ReplayError> {
        let message = SanitizedVersionedMessage::try_new(self.message.clone())
            .map_err(|err| ReplayError::InvalidMessage(err.to_string()))?;
        SanitizedMessage::try_new(
            message,
            SimpleAddressLoader::Enabled(self.loaded_addresses.clone()),
            reserved_account_keys,
        )
        .map_err(|err| ReplayError::InvalidMessage(err.to_string()))
    }
}
