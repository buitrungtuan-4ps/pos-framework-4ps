---
kind: fixed
---
- **A combo's slot option is never priced below zero.** A menu whose combo would offer a slot
  option below zero on a channel (item + a negative amount or percent that ends below zero) is now
  refused at publish with a `422` naming the combo, the slot, the option and the channel. Before,
  it published and the till then refused every line that chose that option
  (`MODIFIER_SELECTION_INVALID`), because the combo's price split cannot take negative extras off.
  An option that takes money off but stays at zero or more still compiles.
