---
kind: added
---
- **A part of the order screen that fails shows its own error, not a blank screen.** Each region of
  the order screen (header, bill, menu and the rest) is inside an error boundary: one that fails
  while it draws says "This part of the screen could not be shown" with **Try again**, and the
  bill, Send and Take payment beside it keep working. (migration step 2.8)
