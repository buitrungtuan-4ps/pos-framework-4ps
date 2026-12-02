---
kind: fixed
---
- **Choosing a store's country fills its timezone and tax ID label too.** Store settings had two
  country pickers, and "Start from a country" with Japan or India left the timezone on
  Asia/Ho_Chi_Minh and the tax ID label on "MST". There is now one Country picker and a "Fill every
  field from this country" button; both set the country's timezone (Asia/Tokyo, Asia/Kolkata) and
  its label (登録番号, GSTIN), and replace a value that only came from the previous country's pack.
  A label somebody typed is kept. The reference country (ZZ) is offered only on a development build.
