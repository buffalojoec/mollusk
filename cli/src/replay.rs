//! Replay a historical transaction from a ledger against a candidate program.

use {
    clap::Args,
    mollusk_svm::result::types::TransactionResult,
    mollusk_svm_replay::{execution_result, ledger::LedgerConfig, ReplayContext, Replayer},
    solana_pubkey::Pubkey,
    solana_signature::Signature,
    std::{error::Error, path::PathBuf, str::FromStr},
};

#[derive(Args)]
pub struct ReplayArgs {
    /// Path to the Agave ledger directory containing the transaction.
    #[arg(long)]
    ledger: PathBuf,
    /// Signature of the transaction to replay.
    #[arg(long, value_parser = Signature::from_str)]
    signature: Signature,
    /// The ID of the program to swap for the candidate ELF.
    #[arg(long, value_parser = Pubkey::from_str)]
    program_id: Pubkey,
    /// Path to the candidate program ELF.
    #[arg(long)]
    elf: PathBuf,
    /// Directory containing the snapshot archives to load from. Defaults to
    /// the ledger directory.
    #[arg(long)]
    snapshot_archives_dir: Option<PathBuf>,
    /// Directory accounts are unpacked into. Defaults to
    /// `<ledger>/mollusk-replay`.
    #[arg(long)]
    work_dir: Option<PathBuf>,
    /// A feature to activate for the candidate run, on top of those active at
    /// the transaction's slot. The sanity check always uses the historical
    /// feature set. May be repeated.
    #[arg(long = "activate-feature", value_parser = Pubkey::from_str)]
    activate_features: Vec<Pubkey>,
    /// Enable emission of program logs to stdout. Disabled by default.
    #[arg(long)]
    program_logs: bool,
}

pub fn run(args: ReplayArgs) -> Result<(), Box<dyn Error>> {
    // Mollusk resets the logger whenever an instance is created, but always
    // honors `RUST_LOG`, so the filter is set through the environment.
    if std::env::var_os("RUST_LOG").is_none() {
        let filter = if args.program_logs {
            "solana_runtime::message_processor=debug"
        } else {
            "error"
        };
        std::env::set_var("RUST_LOG", filter);
    }
    solana_logger::setup_with_default("error");

    let elf = mollusk_svm::file::read_file(&args.elf);

    println!("Loading transaction {} from the ledger...", args.signature);
    let context = ReplayContext::from_ledger(
        &args.ledger,
        &args.signature,
        &LedgerConfig {
            snapshot_archives_dir: args.snapshot_archives_dir,
            work_dir: args.work_dir,
        },
    )?;
    let slot = context.slot;

    let mut replayer = Replayer::new(context)?;
    if !args.activate_features.is_empty() {
        replayer.activate_candidate_features(&args.activate_features)?;
    }
    let report = replayer.verify(&args.program_id, &elf)?;

    println!("Slot:      {slot}");
    println!("Recorded:  {:?}", report.recorded);
    println!("Baseline:  {}", describe(&report.baseline));
    println!("Candidate: {}", describe(&report.candidate));
    for feature_id in &args.activate_features {
        println!("  with feature {feature_id} activated");
    }

    if !report.candidate_matches() {
        return Err("candidate result does not match the recorded result".into());
    }

    println!("Candidate matches the recorded result.");
    Ok(())
}

fn describe(result: &TransactionResult) -> String {
    format!(
        "{:?} ({} CUs)",
        execution_result(result),
        result.compute_units_consumed
    )
}
