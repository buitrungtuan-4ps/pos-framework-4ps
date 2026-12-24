# C9 — Internal audit, management review and nonconformities

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 clauses 9.2, 9.3 and 10.

## 1. Internal audit programme (9.2)

- Every clause 4–10 and every applicable Annex A control is audited at least once in a three-year
  cycle; controls behind a high or critical risk (C3) every year.
- The auditor is independent of the work audited (not the engineer who built a control); an
  external auditor may be used.
- Each audit has a plan (scope, criteria, dates), a report, and its findings logged in §4.

| Quarter | Audit focus |
|---|---|
| Q1 | Release signing and key custody (A1, A8); change management (A.8.32) |
| Q2 | Access control, SSO and the quarterly access review (B4, B5); people processes (C8) |
| Q3 | Encryption at rest and in transit (A2–A7); backups and the restore drill (C7) |
| Q4 | Incident handling (C6); suppliers (C5); clauses 4–7 before the management review |

## 2. Management review (9.3)

At least once a year, and before the Stage 1 audit. Template for the minutes:

```
Date / attendees (top management, ISMS lead, technology lead):
1. Actions from the previous review: status
2. Changes in internal and external issues (C1 §2) and interested parties' needs
3. Performance: objectives (C2 §2), incidents, nonconformities, audit results,
   monitoring (restore drills, access reviews, training results), supplier performance
4. Risk assessment results and treatment plan status (C3)
5. Opportunities for improvement
Decisions: changes to the ISMS, resources, risk acceptance (with dates)
Actions: owner, due date
Signed:
```

## 3. Measures reported

| Measure | Target | Source |
|---|---|---|
| Releases signed outside CI by a named holder | 100% | Release log |
| Nightly restore drills passed | ≥ 98% a quarter | Drill output |
| Access reviews done on time | 4 a year | B5 report |
| Incidents closed with a post-mortem within 10 working days | 100% | C6 log |
| Staff in scope trained and passed this year | 100% | C8 records |
| Store servers reporting disk encryption and TPM | 100% (90 days for existing stores) | Console (A5) |

## 4. Nonconformity and corrective action log (10.2)

| ID | Found (date, source) | Requirement | Description | Root cause | Correction | Corrective action (owner, due) | Verified (date, by) |
|---|---|---|---|---|---|---|---|
| NC-001 | — | — | — | — | — | — | — |
