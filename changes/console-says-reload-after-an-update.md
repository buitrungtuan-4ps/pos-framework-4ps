---
kind: fixed
---
- **A console tab opened before an update says "reload" instead of showing a blank screen.** A
  screen whose chunk the new build no longer serves now shows "A new version of the console is
  available" with a Reload button, and Vite's preload failure is caught the same way. Any other
  fault in a screen takes only the page area, with Try again, and the nav keeps working.
