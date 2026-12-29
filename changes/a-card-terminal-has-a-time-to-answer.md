---
kind: added
---
- **A store sets how long its card terminal has to answer**, with `billing.card_answer_wait_seconds`: 30 to 300
  seconds, 120 until set. After that the bill is held and a person looks the card up, confirms it or
  cancels it. A till that finds the terminal still being asked, by itself or by another till, says so and
  waits for the answer.
