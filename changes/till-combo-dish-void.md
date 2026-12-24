---
kind: added
---
- **The till sells a combo and can void one of its dishes.** A combo opens the option sheet with
  one section per slot at the combo's price, and its line lists the chosen dishes under it with
  each dish's share where the edge sends one. Where the store's `combo_component_void` setting is
  `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT`, each dish has **Void this dish**: the line
  void's reason picker, and a manager's approval once the line has fired. The dish and its share
  then leave the line on every till. Under the default, which voids a combo whole, the button is
  not offered (ADR-0295).
