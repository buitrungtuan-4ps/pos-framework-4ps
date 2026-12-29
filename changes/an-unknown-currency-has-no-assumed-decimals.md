---
kind: fixed
---
- **An amount in a currency whose decimals are not known yet is no longer read as having none.** Until the
  store server, or in the console the list of countries, says how many decimals the currency has, its figures
  are drawn as `—` and a typed one is not accepted. A typed 120 could be stored as 1.20.
