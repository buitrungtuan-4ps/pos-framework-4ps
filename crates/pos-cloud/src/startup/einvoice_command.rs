// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `pos-cloud einvoice held` and `pos-cloud einvoice release`: after a recovery, an operator compares the
//! last correction numbers the cloud knows with the provider's and lets e-invoices go on
//! ([ADR-0388](../../../../docs/adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)
//! decision 8). Run on the cloud's host with the same `POS_CLOUD_CONFIG` as the server.

use core::fmt::Write as _;
use std::io::Write as _;

use store_postgres::{CorrectionNumberRow, PostgresEInvoiceHold, PostgresStore};

const USAGE: &str = "usage: pos-cloud einvoice held\n       pos-cloud einvoice release \
[<tenant id> <symbol>/<the provider's last number>]...";

/// Runs the command when `args` names it, or answers `None` for a boot.
pub(crate) async fn command(args: &[String]) -> Option<Result<(), Box<dyn std::error::Error>>> {
    if args.get(1).map(String::as_str) != Some("einvoice") {
        return None;
    }
    Some(run(args.get(2..).unwrap_or_default()).await)
}

async fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let provider_last = match verb.as_str() {
        "held" if rest.is_empty() => None,
        "release" => Some(provider_numbers(rest)?),
        _ => return Err(USAGE.into()),
    };
    let config = super::load_config()?;
    let store = PostgresStore::connect(&config.database_url).map_err(|error| error.to_string())?;
    super::bring_schema_up(&store).await?;
    let hold = store.einvoice_hold();
    let text = match provider_last {
        None => held(&hold).await?,
        Some(numbers) => release(&hold, &numbers).await?,
    };
    std::io::stdout().lock().write_all(text.as_bytes())?;
    Ok(())
}

async fn held(hold: &PostgresEInvoiceHold) -> Result<String, Box<dyn std::error::Error>> {
    let Some(reason) = hold.reason().await? else {
        return Ok("e-invoices are not held\n".to_owned());
    };
    let mut text = format!(
        "e-invoices are held: {reason}\nThe last correction number this cloud knows, to compare with the \
         provider's:\n"
    );
    let rows = hold.correction_numbers().await?;
    if rows.is_empty() {
        text.push_str("  none: no correction was ever numbered\n");
    }
    for row in rows {
        let last = row.last_number.as_deref().unwrap_or("none yet");
        writeln!(text, "  {} {}  {last}", row.tenant_id, row.symbol)?;
    }
    Ok(text)
}

async fn release(
    hold: &PostgresEInvoiceHold,
    numbers: &[CorrectionNumberRow],
) -> Result<String, Box<dyn std::error::Error>> {
    if hold.reason().await?.is_none() {
        return Err("e-invoices are not held, so nothing was changed".into());
    }
    let known = hold.correction_numbers().await?;
    for row in numbers {
        let ours = known
            .iter()
            .find(|ours| ours.tenant_id == row.tenant_id && ours.symbol == row.symbol)
            .ok_or_else(|| {
                format!(
                    "tenant {} has no correction symbol {}; nothing was changed",
                    row.tenant_id, row.symbol
                )
            })?;
        if ours.last_number > row.last_number {
            return Err(format!(
                "{} is below the last number this cloud gave; nothing was changed",
                row.last_number.as_deref().unwrap_or_default()
            )
            .into());
        }
    }
    hold.release(numbers).await?;
    tracing::warn!(
        raised = numbers.len(),
        "an operator released the e-invoices held after a recovery"
    );
    Ok("released: e-invoices are submitted and corrections numbered again\n".to_owned())
}

/// The pairs of `<tenant id> <symbol>/<number>` in `args`.
fn provider_numbers(args: &[String]) -> Result<Vec<CorrectionNumberRow>, String> {
    let pairs = args.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err(USAGE.to_owned());
    }
    pairs
        .map(|pair| {
            let (Some(tenant), Some(number)) = (pair.first(), pair.get(1)) else {
                return Err(USAGE.to_owned());
            };
            let (symbol, sequence) = number
                .split_once('/')
                .ok_or_else(|| format!("'{number}' is not a number such as 1C26MAZ/00000042"))?;
            let sequence: u32 = sequence
                .parse()
                .map_err(|_| format!("'{number}' is not a number such as 1C26MAZ/00000042"))?;
            Ok(CorrectionNumberRow {
                tenant_id: tenant.clone(),
                symbol: symbol.to_owned(),
                last_number: Some(format!("{symbol}/{sequence:08}")),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::provider_numbers;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_number_is_read_whatever_zeros_it_was_typed_with() {
        let rows = provider_numbers(&words("T1 1C26MAZ/42 T2 1C26MAY/00000007")).expect("read");
        let last: Vec<_> = rows.iter().map(|row| row.last_number.as_deref()).collect();
        assert_eq!(last, [Some("1C26MAZ/00000042"), Some("1C26MAY/00000007")]);
        assert!(provider_numbers(&words("T1")).is_err());
        assert!(provider_numbers(&words("T1 42")).is_err());
        assert_eq!(provider_numbers(&[]), Ok(Vec::new()));
    }
}
