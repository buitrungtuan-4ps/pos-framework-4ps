# C6 — Information security incident response plan

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review by the ISMS lead. Names, phone numbers and the on-call rota are kept
> outside the repository.*

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

ISO/IEC 27001:2022 A.5.24–A.5.28, A.6.8. Builds on SECURITY.md ("Handling a suspected breach").

## 1. Reporting

- **Staff and stores:** report to the ISMS lead's channel (`[security contact]`) at once, by phone
  for anything marked high or critical below. Do not investigate first, do not delete anything.
- **Outside researchers:** privately, as SECURITY.md says; acknowledged within two working days.
- **Automatic signals** that open an incident: a broken hash chain (chain findings screen), a
  failed nightly restore drill, a fleet-wide self-test failure or rollback, an alert from the
  monitoring channel (B6), a secret found by the CI scanner.

## 2. Severity

| Level | Examples | First response | Who is told |
|---|---|---|---|
| **Critical** | Forged or unsigned release installed; release key exposed; one tenant reads another's data; personal data of many people exposed | Within 1 hour, any time | Top management, legal / DPO, key holders |
| **High** | Personal data of a few people exposed; a store server stolen without disk encryption; supplier credentials leaked; console account taken over | Within 4 hours | ISMS lead, legal / DPO |
| **Medium** | Many stores unable to sync; a vulnerability with a known exploit in a dependency; a lost till | Next working day | ISMS lead |
| **Low** | A policy breach without exposure; a phishing attempt reported and not clicked | Within a week | ISMS lead |

Severity can only go up during an incident until the post-mortem sets the final level.

## 3. Steps

1. **Contain.** Disable the affected integration or endpoint for the tenant; revoke the session,
   device token or store key; pause a rollout with the kill switch; rotate an exposed secret. Never
   block stores from selling unless the sale itself is the danger.
2. **Preserve evidence** (A.5.28): keep the audit log rows, the hash-chain findings, the relevant
   logs and a copy of affected files; record who touched what and when. Do not reboot or wipe a
   machine before its disk has been imaged when the incident is high or critical.
3. **Assess**: what data, which tenants and stores, since when, which countries' residents.
4. **Notify** as the law of each affected country requires. The operator decides, with legal
   (SECURITY.md); typical clocks: GDPR 72 hours to the authority; Vietnam Decree 13/2023 72 hours
   to the Ministry of Public Security. Legal confirms the duties per incident.
5. **Eradicate and recover**: fix the cause, restore from backup if needed (C7), watch for
   recurrence.
6. **Close** with a post-mortem within 10 working days.

## 4. Roles

| Role | During an incident |
|---|---|
| Incident lead (ISMS lead, or the on-call engineer until they arrive) | Decides severity, runs the steps, keeps the log |
| Technology lead | Containment and recovery |
| Legal / DPO | Notification duties, wording to authorities and people affected |
| Release key holders | Revoke and rotate a signing key (A8) |
| Top management | Informed for critical; approves external communication |

## 5. Post-mortem template

```
Incident ID / title:
Severity (final):            Detected:            Contained:            Closed:
What happened (timeline, facts only):
Impact (data, tenants, stores, countries, trading lost):
Root cause (five whys):
What went well / what did not:
Actions (owner, due date, linked PR or risk-register row):
Notifications made (to whom, when):
Evidence kept (where):
```

Lessons feed the risk register (C3) and, where a control failed, the Statement of Applicability
(C4) and the next internal audit (C9).
