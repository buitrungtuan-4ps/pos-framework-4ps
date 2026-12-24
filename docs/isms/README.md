# ISMS documents (ISO/IEC 27001:2022)

> **Bản nháp do AI soạn — chờ người phụ trách ISMS duyệt.**
> *AI-drafted — awaiting review and approval by the ISMS lead.* Nothing here is in force until the
> ISMS lead approves it and top management signs where a document says so.

**Status** Draft · **Owner** ISMS lead (to be appointed) · **Last reviewed** 2026-12-16

The documents an organisation running POS needs for an ISO/IEC 27001 certification, pre-filled
from what this repository already records. They are kept here, in the repository, so every change
has a history, an author and a reviewer: that is ISO/IEC 27001 clause 7.5 (documented information)
for free. `[ORGANISATION]` stands for the organisation that operates POS and seeks certification;
POS itself is a community framework (ADR-0274) and names no company.

| # | Document | ISO/IEC 27001 |
|---|---|---|
| C1 | [Scope and interested parties](01-scope-and-interested-parties.md) | 4.1–4.4 |
| C2 | [Information security policy](02-information-security-policy.md) and [topic policies](02-topic-policies.md) | 5.2, A.5.1 |
| C3 | [Risk methodology](03-risk-methodology.md) and [risk register](03-risk-register.md) | 6.1.2, 6.1.3, 8.2, 8.3 |
| C4 | [Statement of Applicability](04-statement-of-applicability.md) | 6.1.3 d |
| C5 | [Asset register](05-asset-register.md) and [supplier register](05-supplier-register.md) | A.5.9–A.5.11, A.5.19–A.5.23 |
| C6 | [Incident response plan](06-incident-response.md) | A.5.24–A.5.28, A.6.8 |
| C7 | [Business continuity plan](07-business-continuity.md) | A.5.29, A.5.30, A.8.13, A.8.14 |
| C8 | [People and awareness](08-people-and-awareness.md) | A.6.1–A.6.7 |
| C9 | [Internal audit and management review](09-internal-audit-and-management-review.md) | 9.2, 9.3, 10 |
| C10 | [Pentest scope](10-pentest-scope.md) | A.5.35, A.8.29, A.8.34 |
| A8 | [Cryptography policy and key register](11-cryptography-and-key-register.md) | A.8.24, A.5.17 |
| C11 | [OWASP ASVS Level 2 self-assessment](12-asvs-self-assessment.md) | A.8.26, A.8.29 |

## Document control

- **Change:** a pull request. The ISMS lead (or a deputy they name) approves every change to this
  folder; a document's **Last reviewed** date moves when it is reviewed, even without a change.
- **Review:** every document at least once a year, and after a major incident, an audit finding or
  a change of scope.
- **Approval record:** the merged pull request is the record. A document that needs top
  management's signature says so in its header, and the signed copy is filed by the ISMS lead.
- **Classification:** these documents are T3 Internal unless a document says otherwise. A register
  that names people or suppliers' contract terms is kept outside the repository and referenced here.
