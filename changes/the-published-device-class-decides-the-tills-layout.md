---
kind: changed
upgrade_note: A till whose published device class disagrees with its screen width now draws the published class's layout (a tablet published as `DEVICE_CLASS_TERMINAL` gets the terminal layout; a wide screen published as `DEVICE_CLASS_PHONE` gets the phone layout). Check the `device_class` of each `TERMINAL` entry in the store's `devices` node before rolling out; a device that names none still follows its width.
---
- **The device class the store publishes for a till decides its layout, even where the screen
  width says otherwise** (ADR-0321 decision 4). The class is the root's `data-device-class`, taken
  from the published class, else the class the device was last published (remembered so a reload
  does not flip the layout before the edge answers), else the width. `tablet:` and `terminal:` are
  variants on it, and `kds:` and `kiosk:` join them.
