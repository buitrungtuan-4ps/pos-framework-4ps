# C3 — Risk assessment and treatment methodology

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review and approval by the ISMS lead.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 clauses 6.1.2, 6.1.3 and 8.2–8.3. The register itself is
[03-risk-register.md](03-risk-register.md).

## 1. When risks are assessed

- Once a year, in full, before the management review (C9).
- When something significant changes: a new country, a new supplier holding personal data, a new
  product (for example POS Mobile), a change to a security boundary (every such change already
  needs an ADR, AGENTS.md §7: the ADR's "consequences accepted" section feeds the register).
- After an incident or an audit finding.

## 2. How a risk is identified

A risk is **an asset × a threat × a weakness**. Sources: the asset register (C5), the security
reviews (`docs/security-review.md`, `docs/security-review-overhaul.md`), the human and legal gates
(`docs/gate-register.md`), ADRs, incidents, pentest reports and supplier assessments.

## 3. Scoring

**Likelihood (L)**, over the next 12 months: 1 rare · 2 unlikely · 3 possible · 4 likely ·
5 almost certain.

**Impact (I)**, the worst of:

| | Trading | Data | Legal / reputation |
|---|---|---|---|
| 1 | none | none | none |
| 2 | one store slowed, still selling | T3 exposed | internal note |
| 3 | one store unable to sell for under an hour | T2 exposed, or T1 of a few people | complaint, local press |
| 4 | many stores unable to sell, or one for a day | T1 of many people, or a key exposed | regulator notified |
| 5 | the fleet unable to sell | every tenant's data, or a forged release installed | fine, licence or certification at risk |

**Score** = L × I. **Levels:** 1–4 low · 5–9 medium · 10–16 high · 20–25 critical.

## 4. Treatment and acceptance

- **Critical and high:** treated (reduce, avoid or transfer) with a dated plan item and an owner.
  Only top management may accept one, in writing, for at most 12 months.
- **Medium:** treated or accepted by the ISMS lead, with a reason.
- **Low:** accepted and reviewed yearly.
- Each treatment names the Annex A control(s) it relies on, which keeps the register and the
  Statement of Applicability (C4) consistent.
- **Residual risk** is scored again once the treatment is done; the risk owner accepts it.

## 5. Risk owners

The person who owns the asset or the process owns the risk. Until people are named, the register
uses roles: ISMS lead, technology lead, release key holders, legal / DPO, store operations.
