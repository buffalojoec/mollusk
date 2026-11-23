# Handoff: historical transaction replay (`mollusk-svm-replay`)

WIP notes for the next agent. Delete this file before the work is turned into
a real PR.

## Goal

Given a historical transaction signature, an Agave ledger directory
(blockstore + `genesis.bin` + snapshot archives), and user-provided program
bytes:

1. Pull the transaction and its status meta from the blockstore.
2. Rebuild the exact pre-execution state.
3. Sanity replay against the *historical* program bytes. It must reproduce the
   recorded execution result. Only the result is compared for now, not CUs,
   logs, or account state.
4. Replay with the user's program bytes swapped in and compare the result
   against the recorded one.
5. Optionally force-activate features for the candidate run only (step 4).
   The sanity run always uses the historical feature set.

## Status

- Implemented and unit tested. Also validated end to end against a local
  `solana-test-validator` ledger (see below).
- **Not yet done:** a run against a real mainnet ledger and snapshot. That's
  the main reason for this handoff. The previous agent had no access to
  recent snapshots.
- **Not yet run:** the `cargo hack --feature-powerset --no-dev-deps check`
  step of tier2 (`make check-features`). The user asked to defer it until the
  work is completely done because it's slow. Run it at the very end.
- The tier2 "Cargo.lock consistency" step failed earlier only because
  `Cargo.lock` was uncommitted. It should pass now that it's committed.

## Layout

### Harness (`harness/`)

- `Mollusk::process_sanitized_message(&SanitizedMessage, &[(Pubkey, Account)])`
  executes a pre-built message as-is: original key order, v0 loaded
  addresses, and reserved-key demotion all preserved.
  `process_transaction_instructions` now compiles a message and shares the
  same private `process_compiled_message` path.
- `compile_accounts::build_transaction_accounts` is now `pub`. It takes its
  program IDs from `message.program_instructions_iter()` rather than
  `&[Instruction]`.
- Tests are in `harness/tests/sanitized_message.rs`:
  - parity with the legacy path;
  - v0 writable and readonly loaded addresses;
  - reserved-key demotion.

### Replay crate (`replay/`, crate `mollusk-svm-replay`)

- `context.rs`: `ReplayContext` is a data-only description of the pre-state:
  - slot;
  - `VersionedMessage` plus `LoadedAddresses`;
  - reserved keys;
  - accounts;
  - `agave_feature_set::FeatureSet`;
  - epoch stake;
  - fee;
  - recorded status.

  It can be built by hand, which is how the tests build it, or from a ledger.
- `replayer.rs`: `Replayer`.
  - `new(context)` validates the context and extracts the historical programs:
    - loader v1/v2: the raw data;
    - loader v3: the programdata account minus its metadata;
    - loader v4: rejected.
  - `new` also decodes the sysvars, orders the accounts by message key, and
    deducts the fee from the payer. Agave deducts it before execution.
  - `replay()` runs the historical bytes with the historical environment.
  - `replay_with_program(id, elf)` runs the candidate bytes with the candidate
    environment.
  - `verify(id, elf)` runs the sanity check, then the candidate, and returns
    a `ReplayReport`. Use `report.candidate_matches()` on it.
  - `activate_candidate_features(&[Pubkey])` rebuilds the candidate
    `Environment`: feature set, reserved keys (via
    `ReservedAccountKeys::update_active_set`) and compute budget. Feature IDs
    are validated against `FEATURE_NAMES`.
  - `execution_result(&TransactionResult)` folds Mollusk's rent-check
    `TransactionError` into the comparable `Result<(), TransactionError>`.
- `ledger.rs` is gated behind the `ledger` feature and adds
  `ReplayContext::from_ledger(ledger_path, &Signature, &LedgerConfig)`:
  1. Open the blockstore with `AccessType::ReadOnly`.
  2. `get_rooted_transaction_status(sig)` gives the slot.
  3. `get_complete_block(slot)` gives the transaction's position in the block.
  4. Load the highest full snapshot at or below the slot, plus the matching
     incremental snapshot at or below the slot. Then
     `process_blockstore_from_root` with `halt_at_slot` at the parent.
  5. `Bank::new_from_parent(parent, leader, slot)`.
  6. Execute each preceding transaction in the block one at a time with
     `try_process_entry_transactions`. Each result is checked against its
     recorded status.
  7. Capture the context:
     - message keys, loaded keys, sysvars and loader-v3 programdata;
     - `bank.feature_set`, which is authoritative and accounts for activation
       at epoch boundaries;
     - `bank.get_reserved_account_keys()`;
     - `bank.epoch_vote_accounts`;
     - `meta.fee` and `meta.status`.
- `error.rs`: `ReplayError`.
- Tests are in `replay/tests/replayer.rs`, 10 of them, using the
  `test-programs/primary` and `instructions_sysvar` ELFs.

### CLI (`cli/`, feature `replay`)

```
cargo run -p mollusk-svm-cli --features replay -- replay \
  --ledger <LEDGER_DIR> \
  --signature <SIG> \
  --program-id <PROGRAM_ID> \
  --elf <PATH_TO_CANDIDATE.so> \
  [--snapshot-archives-dir <DIR>]   # default: the ledger dir
  [--work-dir <DIR>]                # default: <ledger>/mollusk-replay (accounts unpack here)
  [--activate-feature <FEATURE_ID>]...  # candidate run only, repeatable
  [--program-logs]
```

It prints the Slot, Recorded, Baseline and Candidate lines, with CUs on the
two runs. It exits non-zero if the sanity check fails or if the candidate
result doesn't match the recorded one.

### Other changes

- `README.md` has a new "Replaying Historical Transactions" section.
- `programs/token-2022/src/extensions.rs` migrates off a deprecated
  `spl-token-2022-interface` API. The workspace has to move to `3.1.x` because
  `solana-account-decoder 4.4.0`, pulled in by `solana-ledger`, requires
  `^3.1.0`, and clippy `-D warnings` rejects the deprecation.

## Dependency notes and gotchas

- **RocksDB fork.** `solana-ledger` doesn't build against crates.io `rocksdb`.
  The root `Cargo.toml` has a `[patch.crates-io]` for Anza's
  `rust-rocksdb` fork at the same rev Agave v4.4.x uses. Only the replay
  crate's `ledger` feature pulls it in. That feature is non-default, so the
  crate still packages without it.
- **Agave crate versions.** The new Agave crates are pinned at **4.4.0**, not
  4.4.1. Using 4.4.1 bumps the whole SVM stack.
- **`filetime` pin.** `filetime` is pinned to 0.2.29 in `Cargo.lock`. 0.2.30
  fails to build on the repo's nightly (`fs_set_times`).
- **BankForks lifetime.** The program cache's fork graph is a weak reference
  to `BankForks`. `BankForks` must outlive the banks, and the target bank must
  be inserted into it. Otherwise there's a panic at `loaded_programs.rs:628`.
- **Lock ordering.** Create the bank with `Bank::new_from_parent` *before*
  taking `bank_forks.write()`. Building it inside the lock deadlocks.
- **Scheduler pool.** `process_blockstore_from_root` needs a unified scheduler
  pool installed on the `BankForks`.
- **Logging.** Mollusk resets the logger on every `Mollusk::default()` but
  honors `RUST_LOG`, so the CLI sets `RUST_LOG` when it's unset.
- **Test ELFs.** Stale or missing test ELFs make unrelated harness tests fail,
  for example `test_cpi` CU counts and `elf_loading`. Run
  `make build-test-programs` and `make build-test-elfs` first.

## Known limitations (v1)

- Only the execution result is compared. CUs, logs, inner instructions,
  return data and post-state are not.
- These are rejected:
  - durable-nonce transactions (`UnsupportedDurableNonce`);
  - loader-v4 programs;
  - recorded statuses that aren't `InstructionError` or
    `InsufficientFundsForRent`, which return `TransactionNotExecuted`.
- The candidate swap only replaces the executable that's loaded. The
  programdata account bytes stay historical.
- Forced features don't emulate one-time activation effects, such as builtin
  to BPF migrations at an epoch boundary.
- Building a context from the ledger is slow: snapshot load plus replay to
  the parent. It isn't cached yet. Serializing `ReplayContext` to disk would
  make repeated candidate runs cheap.

## Local end-to-end reproduction (already done)

1. Build the primary test program: `make build-test-programs`.
2. Start a test validator with the program deployed:

   ```
   solana-test-validator --ledger <DIR> --reset \
     --upgradeable-program 3fY7Nj5CN8ZDsN8XWxhAtHkgr96d2QAvfn7PrHt5joqg \
       target/deploy/test_program_primary.so <UPGRADE_AUTHORITY>
   ```

3. Send a few primary-program CPI-transfer transactions back to back so they
   land in the same block. Use instruction tag `2` followed by a u64 lamports
   value, with accounts `[payer (signer, writable), recipient (writable),
   system program]`.
4. Wait for a snapshot to pass the target slot, so a snapshot sits below it.
   The default interval is 100 slots. Then stop the validator.
5. Run the CLI. The expected results are:
   - the same ELF gives a match;
   - `target/deploy/test_program_instructions_sysvar.so` gives a mismatch and
     exit 1;
   - a wrong `--program-id` gives `ProgramNotInTransaction`;
   - a bogus `--activate-feature` gives `UnknownFeature`.

   Replay took about 5 seconds.

## Next steps for the agent with snapshot access

1. Pick a mainnet transaction whose slot is covered by the ledger's blockstore.
   You need a full snapshot (plus an incremental, optionally) at or below the
   parent slot, and blockstore data from the snapshot slot up to the target
   slot. Start with a simple loader-v3 program invocation that isn't a durable
   nonce transaction.
2. Run `mollusk replay` with the program's on-chain ELF as `--elf`. Expect a
   match.
3. Check that the sanity check holds across different shapes:
   - v0 with lookup tables;
   - CPI-heavy;
   - a failed transaction (`InstructionError`);
   - a transaction late in its block, which exercises the preceding-transaction
     replay.
4. Report any `SanityCheckFailed`. Each one is a fidelity bug in pre-state
   reconstruction or in the Mollusk environment.
5. Once the user says the work is done, run the full tier2 checks, including
   the feature-powerset check:
   `~/.veronica/ci/run.sh anza-xyz/mollusk tier2 <repo_path>`

### Data sources

- Old Faithful has no account snapshots, only per-epoch CARs of blocks,
  transactions and metadata.
- Jetstreamer has no account state and isn't maintained.
- Solana Foundation warehouse buckets are requester-pays. List them with
  `gsutil -u <GCP_PROJECT> ls gs://mainnet-beta-ledger-us-ny5/`.
