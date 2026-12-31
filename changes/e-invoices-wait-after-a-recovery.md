---
kind: added
upgrade_note: "New operator's commands on the server: `pos-cloud einvoice held` and `pos-cloud einvoice release`."
---
- **After the cloud is recovered, e-invoices wait for a person** (ADR-0388): nothing is submitted and no
  correction is numbered until an operator has compared the last numbers with the provider's, so that no
  number is given twice. Stores go on selling and issuing.
