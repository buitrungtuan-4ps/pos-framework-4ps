# C8 — People: joiners, leavers and awareness training

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead and HR. Personnel records are T1 and are kept by
> HR, never in the repository.*

**Status** Draft · **Owner** ISMS lead (to be appointed), with HR · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.6.1–A.6.7, A.5.11, A.5.18.

## 1. Before joining (A.6.1, A.6.2, A.6.6)

- Background checks proportionate to the role and allowed by local law; stricter for release key
  holders and anyone with production access.
- The employment or contractor agreement includes confidentiality, acceptable use, the duty to
  report incidents and the return of assets; an NDA where no contract covers it.

## 2. Joining checklist

| Step | Done by | Record |
|---|---|---|
| Accounts created on request, per person, least privilege (identity provider, code hosting, console role) | ISMS lead / technology lead | Access request |
| Laptop issued with disk encryption and screen lock | IT | Asset register (C5) |
| Policies read and acknowledged (C2) | New joiner | Signed acknowledgement |
| Awareness induction (§4) within the first two weeks | ISMS lead | Attendance |

## 3. Leaving or changing role checklist (A.6.5, A.5.11)

| Step | When | Record |
|---|---|---|
| Identity-provider account disabled (closes console SSO) | Last day, before leaving | Leaver ticket |
| Code-hosting and cloud-provider access removed; break-glass secrets they knew rotated | Last day | Leaver ticket |
| Console role removed; any till staff code and PIN retired at the stores | Last day | Audit log |
| Laptop, hardware keys and badges returned; laptop wiped | Last day | Asset register |
| If a release key holder: the second holder signs, a new holder is named, keys rotated (A8) | Within 30 days | Key register |
| Other shared secrets the person knew rotated | Within 7 days | Key register |
| Reminder of confidentiality duties after leaving | Exit meeting | Leaver ticket |

## 4. Awareness training plan (A.6.3)

| Audience | Content | When |
|---|---|---|
| Everyone in scope | The policies; classification T1/T2/T3; phishing; reporting an incident; lost devices | Induction and yearly |
| Engineers | AGENTS.md rules; secure coding; secrets never committed; ADRs for sensitive changes; reviewing AI-assisted PRs | Induction and yearly |
| Release key holders | The signing and rotation procedure (A1, A8); what to do on loss | Before first signing and yearly |
| Store managers | Device rules (topic policy §7); personal data at the till; reporting a stolen machine | At store opening and yearly |

### Test (example questions; pass mark 80%)

1. A guest's phone number is needed to fix a delivery bug. Where may it appear? *(Nowhere outside
   the store's own record: not in a ticket, a chat, a log or the repository; use fake data.)*
2. You find an API key in a pull request. What do you do first? *(Report it as an incident; the key
   is rotated even if the PR is closed.)*
3. Which class is a supplier's contract? *(T1 Restricted.)*
4. A store's server is stolen. Who do you tell, and how fast? *(The ISMS lead, at once: high
   severity, C6.)*
5. May an AI agent merge a change to the signing process on its own? *(No: changes to keys,
   cryptography or permissions need a human reviewer.)*

Results are recorded per person and reviewed at the management review (C9).

## 5. Disciplinary process (A.6.4)

A deliberate or grossly negligent breach is handled through `[ORGANISATION]`'s disciplinary
procedure, after the incident process (C6) has established the facts.
