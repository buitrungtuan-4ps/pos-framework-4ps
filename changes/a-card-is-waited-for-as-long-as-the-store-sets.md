---
kind: fixed
---
- **A card is waited for as long as the store sets.** The store server cut every request after 60 seconds, so
  a guest who took longer at the terminal was told at a kiosk that the result was not known, whatever
  `billing.card_answer_wait_seconds` said (120 seconds until set, 300 at most). The store server, the till
  and the kiosk now follow that setting for a card; every other request keeps its limit.
