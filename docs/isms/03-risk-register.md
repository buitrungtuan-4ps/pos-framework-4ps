# C3 — Risk register

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. Scores are a starting proposal for the first
> assessment workshop, not a decision.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

Scored with [the methodology](03-risk-methodology.md) (L × I). Sources: the security reviews, the
gate register and the Phase 7 ISO plan (items A1–A8, B1–B8). "Plan" names the item that treats the
risk. Owners are roles until people are named.

| ID | Risk (asset — threat — weakness) | L | I | Score | Treatment | Annex A | Plan / source | Owner |
|---|---|---|---|---|---|---|---|---|
| R01 | Release signing key stolen from CI, a forged update installed on every store | 2 | 5 | 10 | Reduce: sign outside CI, two named holders, yearly rotation | 8.24, 8.32 | A1; gate H1–H3, H17 | Release key holders |
| R02 | Release key lost (holder leaves, hardware fails), no update can ship | 2 | 4 | 8 | Reduce: second holder, offline backup of the key, documented loss procedure | 8.24, 5.29 | A1, A8 | Release key holders |
| R03 | POS Cloud database or object storage read from a stolen disk or snapshot | 2 | 5 | 10 | Reduce: encryption at rest, checked at start | 8.24, 7.10 | A2 | Technology lead |
| R04 | Cloud backup read or lost off-site | 2 | 5 | 10 | Reduce: encrypt before it leaves, off-site at another provider in-country, nightly restore drill | 8.13, 8.24 | A3; gate H10 | Technology lead |
| R05 | Traffic inside the cloud (NATS) read or forged on the host network | 2 | 4 | 8 | Reduce: TLS always on | 8.20, 8.24 | A4; review N1 | Closed: the cell runs no message bus (ADR-0363) |
| R06 | Store server stolen, its disk read (sales, staff and guest personal data) | 3 | 4 | 12 | Reduce: full-disk encryption + TPM, activation refused without it, 90-day deadline for existing stores | 7.9, 8.1, 8.24 | A5; gate L8, P2 | Store operations |
| R07 | Personal fields in a store database read from a copied file | 2 | 4 | 8 | Reduce: field encryption sealed by TPM2/DPAPI | 8.11, 8.24, 5.34 | A6 | Technology lead |
| R08 | Store LAN traffic between till and server sniffed (PINs, orders) | 3 | 3 | 9 | Reduce: HTTPS on the LAN, certificate issued at activation | 8.20, 8.24 | A7 | Technology lead |
| R09 | A key's holder, purpose or rotation unknown, so a leak is not contained | 3 | 3 | 9 | Reduce: key register and crypto policy | 5.9, 8.24 | A8 | ISMS lead |
| R10 | AI or automation merges a harmful change to keys, crypto or permissions | 2 | 4 | 8 | Reduce: human reviewer for that class; AI merges only on green CI under written authorisation | 8.25, 8.32, 5.3 | B1 (Q5) | Maintainers |
| R11 | A vulnerable or tampered dependency ships unnoticed | 3 | 4 | 12 | Reduce: cargo-deny each PR, Dependabot, SBOM signed with each release | 8.8, 8.28, 5.21 | B2 | Maintainers |
| R12 | A store image rebuilt from a moved tag takes a different base | 2 | 3 | 6 | Reduce: pin by digest | 8.8, 8.19 | B3; review I1 | Maintainers |
| R13 | A leaver keeps console access; a shared password is reused | 3 | 4 | 12 | Reduce: SSO via the identity provider, TOTP break-glass, quarterly access review (POS Console, Admins, **Export access review**, ADR-0285) | 5.16–5.18, 8.5 | B4, B5 (Q4) | ISMS lead |
| R14 | An outage or attack goes unnoticed out of hours | 3 | 3 | 9 | Reduce: email alert channel, configured log retention | 8.15, 8.16 | B6 | Technology lead |
| R15 | Guest page on the console's origin widens the console's attack surface | 2 | 3 | 6 | Reduce: separate origin | 8.26, 8.27 | B7; review G1 | Technology lead |
| R16 | A kiosk's device token copied from a public browser | 3 | 2 | 6 | Reduce: kiosk lockdown | 8.1, 8.26 | B7; review K2, gate P13 | Store operations |
| R17 | Webhook flooding or replay at a vendor connection | 2 | 2 | 4 | Reduce: limiter after signature, timestamp in the signature | 8.26 | B7; review V1, V2 | Technology lead |
| R18 | A store server's disk fills and the till stops | 2 | 4 | 8 | Reduce: disk-space alert | 8.6 | B8 | Store operations |
| R19 | No branch protection or code-owner review: one person changes a boundary alone | 3 | 4 | 12 | Reduce: branch protection and CODEOWNERS teams (people's action, AI reports only; `cargo xtask codeowners` checks CODEOWNERS and, with `--github`, reports the branch protection read-only) | 5.3, 8.4, 8.32 | B8; gate H5, H16 | Maintainers |
| R20 | Message bus port reachable from the internet | 2 | 3 | 6 | Reduce: host firewall | 8.20, 8.22 | gate H12 | Closed: the cell runs no message bus (ADR-0363) |
| R21 | Personal data processed without a lawful basis or DPIA | 3 | 4 | 12 | Reduce: legal sign-off before the first live store | 5.31, 5.34 | gate L1, L2, L6 | Legal / DPO |
| R22 | Delivery recipient's data crosses a border with the cell | 2 | 4 | 8 | Reduce: cell in-country or a transfer basis | 5.34, 5.14 | review V3; gate L3 | Legal / DPO |
| R23 | A data-subject request is fulfilled wrongly or late | 2 | 3 | 6 | Reduce: escalation to the Data Protection contact | 5.34 | gate L4; ADR-0076 | Legal / DPO |
| R24 | An unknown card result recorded as paid on one person's word | 3 | 2 | 6 | Reduce: manager approval by default, daily check against the terminal's batch | 5.3, 8.26 | review C1 | Store operations |
| R25 | A real card vendor's reference carries a masked card number to the cloud | 2 | 4 | 8 | Reduce: check the vendor's reference format before go-live; P2PE terminals | 5.34, PCI DSS | review C2 | Technology lead |
| R26 | One fleet token on the bus lets a box subscribe to other stores' wake subjects | 2 | 2 | 4 | Accept until per-store mTLS (ADR-0089) | 8.20 | review N1 | Technology lead |
| R27 | No independent test of the system before live trading | 3 | 4 | 12 | Reduce: independent pentest, fix high and critical findings | 5.35, 8.29 | C10; gate L5 | ISMS lead |
| R28 | Staff fall for phishing or mishandle data | 3 | 3 | 9 | Reduce: onboarding, yearly awareness training with a test | 6.3 | C8 | ISMS lead |
| R29 | A long cloud outage stops reporting and configuration changes | 2 | 3 | 6 | Accept: stores keep selling offline (ADR-0001); BCP covers recovery | 5.29, 5.30, 8.14 | C7 | Technology lead |
| R30 | Copyright and licence notices conflict with the community framework, contributions unclear | 3 | 2 | 6 | Owner and legal decide the licence (ADR-0274) | 5.32 | ADR-0274 | Top management |

## Review log

| Date | What changed | By |
|---|---|---|
| 2026-12-16 | First draft from the repository | AI draft, for the ISMS lead |
