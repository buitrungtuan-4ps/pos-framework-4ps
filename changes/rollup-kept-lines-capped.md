---
kind: fixed
---
- **A store's dashboard rollup no longer grows with every order line ever sold.** To follow a line's
  quantity changes, the rollup keeps each order's lines. It let them go only when an order closed
  with nothing sold, so every settled order's lines stayed forever. It now keeps the 4,096 most
  recent orders' lines, as it already does for bills and delivery orders. A quantity change on a
  line of an older order no longer moves the product mix. Measured over 30 trading days at 500
  bills a day, the rollup went from 11 MB to 7 MB.
