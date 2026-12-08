---
kind: added
---
- **A delivery order taken at the counter has a Recipient card.** Where the store has turned
  `counter.delivery_recipient` on, the till asks for the recipient's name, phone and address (each
  optional) on an open delivery order, saves them to the store server only, and reads them back.
  Off by default; a production store turns it on only after the owner confirms the DPIA and the
  legal review (ADR-0265).
- **A delivery order at the counter shows its menu.** The till now reads the delivery channel's
  price book where the store offers a delivery order type; it showed an empty menu before.
