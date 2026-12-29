// The console's core flows, declared once and read by both halves of the step gate.
//
// `scripts/step-budget.mjs` resolves every step against the source — the screen exists, the nav
// entry exists, the named handler is really called by an interactive element, and that element
// carries `data-step="<action>"`. `tests/replay.spec.mjs` then clicks those same elements in a real
// browser against a real `pos_cloud` and asserts the flow reaches its `outcome`. One declaration
// rather than two, for the reason the till's copy gives: a flow that grows a step says so in a
// single place, and the browser harness cannot drift from the numbers the static gate enforces.
//
// # The fields
//
//  * `task` — what an operator is doing, in their words. The test's name, too.
//  * `budget` — the decided ceiling (D7, or the note's reasoning where D7's number does not fit).
//  * `steps` — the clicks, in order, from the store overview with the menu as a first visit finds it:
//    only Overview open (ADR-0378). A menu heading and a row's action menu are steps of their own; a
//    picker is one step, opening it and choosing. `step-budget.mjs` documents each shape. A step may add
//    `value` when its action sits on several controls that are *not* interchangeable — the catalog
//    tabs, where one `setTab` handler serves five destinations. The element then carries
//    `data-step-value`, and the browser gate clicks that one rather than the first.
//  * `outcome` — `{ screen | file, mark }`: what becomes true when the flow has worked. The screen
//    must carry a `data-outcome="<mark>"` element, and the browser gate waits for it. A flow with
//    no outcome is one the browser could only walk, asserting nothing — the blind spot with extra
//    steps — so the gate requires one.
//  * `unreplayable` — why the browser half skips this flow. A sentence, not a flag: the replay's
//    last test asserts the skipped set is exactly the declared one, so coverage cannot shrink one
//    quiet flow at a time.

export const TASKS = [
  {
    task: "Change an item's price on a menu and publish it to the store",
    budget: 8,
    note: "The flow Q7 exists to measure, and D7's publish ceiling of 6 does not fit it — see the top of this file. Eight: the menu heading, the catalog, its Menus tab, the menu, the placement, the price, the save and the publish. The last step is the operational risk: a price saved and not published leaves the till charging the old one, and neither screen says so. Any proposal to shorten this should shorten the *first* seven, not merge the publish into the save. `openMenuDetail` selects the opened menu in the publish card, so the operator is not asked twice which menu they are working on.",
    steps: [
      { group: "nav.group.menu" },
      { nav: "catalog" },
      { file: "screens/catalog/CatalogShell.tsx", action: "setTab", value: "menus" },
      { file: "screens/catalog/Menus.tsx", action: "openMenuDetail" },
      { file: "screens/catalog/Menus.tsx", action: "openEditPlacement" },
      { file: "screens/catalog/PlacementEditor.tsx", action: "setChannelAmount" },
      { file: "screens/catalog/PlacementEditor.tsx", action: "savePlacement" },
      { file: "screens/catalog/Menus.tsx", action: "doPublish" },
    ],
    outcome: { file: "screens/catalog/Menus.tsx", mark: "menu-published" },
  },
  {
    task: "Check whether a shop is online",
    budget: 1,
    note: "One click, because the store overview is the tenant-scoped index (ADR-0099). It was five screens before that, which is the whole argument for the hub. D7's find ceiling is 3; this sits at 1 and the ceiling holds it there, because the hub is the reason a second click would be a regression rather than a cost.",
    steps: [{ nav: "storeHub" }],
    outcome: { screen: "storeHub", mark: "store-liveness" },
  },
  {
    task: "Provision a new store and get its installer",
    budget: 7,
    note: "Seven, the first of them the menu heading. None is removable: the wizard is not in the sidebar, so it is reached through Stores; the store must exist before a key can be scoped to it; and the key must exist before the installer can embed it. That is the flow D7's create ceiling of 4 cannot hold without unscoping the key from its store or showing the key twice. Since UX Phase 2 the key and the files are a technician's, on their own screen linked at the wizard's end, which shows the key once above the files that already carry it.",
    steps: [
      { group: "nav.group.setup" },
      { nav: "stores" },
      { link: { from: "stores", to: "newStore" } },
      { screen: "newStore", action: "createStore" },
      { link: { from: "newStore", to: "storeTechnician" } },
      { screen: "storeTechnician", action: "issueKey" },
      { file: "components/WizardFiles.tsx", action: "downloadInstaller" },
    ],
    outcome: { file: "components/WizardFiles.tsx", mark: "installer-ready" },
  },
  {
    task: "Replace a store's machine and get its files back",
    budget: 6,
    note: "Six: the menu heading, Stores, the row's menu, the drawer, the key and the files. The drawer and the key are the point rather than overhead: the drawer opens without writing anything (so reading what a dead machine costs cannot mint a credential), and the key is issued deliberately, because it is a new secret and the old one keeps working until somebody revokes it. It was unbounded before this flow existed — the only way to get an installer for an existing store was to create a second store — so the honest comparison is with reading a generator's source.",
    steps: [
      { group: "nav.group.setup" },
      { nav: "stores" },
      { rowMenu: "stores" },
      { screen: "stores", action: "openHandoff" },
      { screen: "stores", action: "issueHandoffKey" },
      { file: "components/HandoffFiles.tsx", action: "downloadHandoff" },
    ],
    outcome: { screen: "stores", mark: "handoff-ready" },
  },
  {
    task: "Publish one menu to a whole cohort of shops",
    budget: 7,
    note: "Seven, the first of them the menu heading, in Đợt phát hành, the one way to push to many shops (UX Phase 5, ux-hq #9). One tap opens the new release, whose name is typed, not tapped. The rest is the instruction itself: which cohort, what kind, which menu, and Hẹn giờ, with the moment left at its default, as soon as it is scheduled. The number still stands against 3N for the same change made shop by shop — 150 taps at fifty shops (ADR-0122) — and the last tap answers with the node × shop report, where fifty separate publishes answered fifty times.",
    steps: [
      { group: "nav.group.history" },
      { nav: "releases" },
      { screen: "releases", action: "openDraft" },
      { file: "screens/releases/NewRelease.tsx", action: "setGroup" },
      { file: "screens/releases/ContentFields.tsx", action: "toggleNode", value: "menu" },
      { file: "screens/releases/ContentFields.tsx", action: "setMenuId" },
      { file: "screens/releases/NewRelease.tsx", action: "scheduleNew" },
    ],
    outcome: { screen: "releases", mark: "release-report" },
  },
  {
    task: "Acknowledge a firing alert",
    budget: 2,
    note: "Two. Acknowledging from the list rather than from a detail drawer is what keeps it at two — the drawer offers the same action for someone who opened it to read the detail first.",
    steps: [{ nav: "alerts" }, { screen: "alerts", action: "acknowledge" }],
    outcome: { screen: "alerts", mark: "alert-acknowledged" },
    unreplayable:
      "an alert has to be *firing*, and the evaluator raises one from a real fleet symptom — a store gone quiet, a background task stalled, a JetStream near its cap. Seeding one means either waiting for a threshold to trip or writing a row the console can act on, which is a fixture that asserts the alert table rather than the flow. Left to the static half until the evaluator can be driven directly.",
  },
  {
    task: "Turn a capability off for a store and publish it",
    budget: 6,
    note: "ADR-0342, its number restated by ADR-0378: six, from the Settings area's Features group: the menu heading, the area, the Features group, a preset, Save draft, and Apply on the group's draft row, which shows what Apply changes as soon as the group opens. The extra click separates saving from applying, so a draft survives a reload and a second admin sees who saved it before it goes live. Six is the ceiling.",
    steps: [
      { group: "nav.group.store" },
      { nav: "settingsArea" },
      { file: "screens/settings-area/NodeGroup.tsx", action: "openNodeGroup", value: "capabilities" },
      { file: "screens/config/CapabilityCard.tsx", action: "applyPreset" },
      { file: "screens/config/CapabilityCard.tsx", action: "saveCapabilityDraft" },
      { file: "screens/settings-area/DraftReview.tsx", action: "applyDraft" },
    ],
    outcome: { file: "screens/settings-area/DraftReview.tsx", mark: "draft-applied" },
  },
  {
    task: "Add a fee, try it on a sample bill and publish it",
    budget: 9,
    note: "Nine, the measured cost, against D7's create ceiling of 4 — and the five over it are the menu heading, the fee itself and the check ADR-0159 asks for. A fee cannot be saved without a code, a name, how it charges and how much: four entries, one of them the kind, because a new fee starts as a percentage (the owner's default shape) and this flow writes an amount per bill. A percentage costs eight, since its rate is typed where the kind was tapped. The eighth tap is the sample bill, which ADR-0159's consequences require before publishing because a fee is part of a price; it is a tap rather than automatic so the bill shown is the one asked for, not one assembled from a half-typed rule. The ninth saves, and is also the publish: every store the rule reaches is republished in the same request and answers in the report this flow ends on, so there is no separate publish to forget — the risk the price flow's last tap exists for.",
    steps: [
      { group: "nav.group.menu" },
      { nav: "fees" },
      { screen: "fees", action: "openCreate" },
      { screen: "fees", action: "setCode" },
      { screen: "fees", action: "setDisplayName" },
      { screen: "fees", action: "setKind", value: "FEE_KIND_AMOUNT_PER_BILL" },
      { screen: "fees", action: "setAmount" },
      { screen: "fees", action: "previewBill" },
      { screen: "fees", action: "saveFee" },
    ],
    outcome: { screen: "fees", mark: "fee-published" },
  },
  {
    task: "Run one package version on every store",
    budget: 5,
    note: "Five: the Kỹ thuật heading, its group, Packages, the version, confirm. The confirm is not ceremony: every store is republished by it, and a store whose edge is too old keeps what it runs, which the dialog says before anything changes (ADR-0189). Rolling back is the same clicks on an earlier version, which is why there is no separate rollback flow to learn.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packages" },
      { screen: "packages", action: "lockVersion" },
      { screen: "packages", action: "confirmLock" },
    ],
    outcome: { screen: "packages", mark: "package-pinned" },
  },
  {
    task: "Publish a new package's first version from the designer",
    budget: 6,
    note: "Six: the Kỹ thuật heading, its group, the designer, start a new package, create it, publish. Naming the package and its version is typing, not clicking. Publish asks the cloud's dry run first and publishes only a draft it accepts, so there is no separate check click on the way (ADR-0190 decision 8); Check exists for a designer who wants the verdict without publishing.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packageDesigner" },
      { screen: "packageDesigner", action: "newPackage" },
      { screen: "packageDesigner", action: "createNamed" },
      { screen: "packageDesigner", action: "publishDraft" },
    ],
    outcome: { screen: "packageDesigner", mark: "package-version-published" },
  },
  {
    task: "Roll every store back to an earlier package version",
    budget: 5,
    note: "Five, the same as running a version: the Kỹ thuật heading, its group, Packages, roll back to the earlier version, confirm. A rollback is pinning the earlier version (ADR-0189), so it is the same act with the earlier version's own button, and the confirm says every store is republished.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packages" },
      { screen: "packages", action: "rollBack" },
      { screen: "packages", action: "confirmLock" },
    ],
    outcome: { screen: "packages", mark: "package-rolled-back" },
  },
  {
    task: "Let each store choose its package version",
    budget: 5,
    note: "Five: the Kỹ thuật heading, its group, Packages, offer a version, save. The first version offered becomes what a store runs until it chooses, so the common case needs no second control; another default is one more pick.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packages" },
      { file: "screens/packages/ChoiceCard.tsx", action: "allowVersion" },
      { file: "screens/packages/ChoiceCard.tsx", action: "saveChoice" },
    ],
    outcome: { file: "screens/packages/ChoiceCard.tsx", mark: "package-choosing" },
  },
  {
    task: "Choose the package version one store runs",
    budget: 4,
    note: "Four: the Kỹ thuật heading, its group, Packages with the store in context, and pick the version. HQ makes the choice for the store (ADR-0189 decision 2); the store's own staff choosing waits for its own record.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packages" },
      { file: "screens/packages/StoreChoiceCard.tsx", action: "chooseForStore" },
    ],
    outcome: { file: "screens/packages/StoreChoiceCard.tsx", mark: "package-chosen" },
  },
  {
    task: "See why a store does not run its pinned package version yet",
    budget: 3,
    note: "Three: the Kỹ thuật heading, its group, and Packages with the store in context. The store's card says what it runs, what it is pinned to, and why it waits — its edge's release, or that it never reported one — in words, so HQ does not have to infer it from two version ids (ADR-0189 decision 5).",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "packages" },
    ],
    outcome: { file: "screens/packages/StorePackageCard.tsx", mark: "package-waiting" },
  },
  {
    task: "See which stores take configuration on the poll alone",
    budget: 3,
    note: "Three: the Kỹ thuật heading, its group, and the fleet, whose table's Config delivery column says, per store, whether it hears the cloud's wake or waits for the 30-second poll, with how long a change took to apply (ADR-0195). It sorts the poll-only stores first.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techServers" },
      { nav: "fleet" },
    ],
    outcome: { file: "screens/fleet/package-columns.tsx", mark: "config-delivery" },
  },
  {
    task: "Rotate a partner's API key",
    budget: 5,
    note: "Five: the Kỹ thuật heading, its group, API keys, Rotate on the key's row, and confirm with the overlap already on one day (ADR-0287 decision 4). The replacement is shown once in the same dialog a new key uses. The overlap choice is a select with a default, not a step, because a day is right for a planned rotation; a leak changes it to none.",
    steps: [
      { heading: "technical" },
      { group: "nav.group.techAccess" },
      { nav: "apiKeys" },
      { file: "screens/api-keys/partner.tsx", action: "openRotation" },
      { file: "screens/api-keys/partner.tsx", action: "rotate" },
    ],
    outcome: { file: "screens/ApiKeys.tsx", mark: "api-key-shown" },
  },
  {
    task: "Give an option a price of its own and save its group",
    budget: 7,
    note: "ADR-0291: an option's price lives on the link, so one Size group serves every pizza. Seven: reach the Modifiers tab (three, with the menu heading), open the group, choose the price mode, type the price, save. The mode is one tap because the five modes are a row of buttons rather than a select. Saving does not publish: the group reaches a store with the menu, which the saved line says.",
    steps: [
      { group: "nav.group.menu" },
      { nav: "catalog" },
      { file: "screens/catalog/CatalogShell.tsx", action: "setTab", value: "modifiers" },
      { file: "screens/catalog/Modifiers.tsx", action: "openEditGroup" },
      { file: "screens/catalog/OptionGroupEditor.tsx", action: "setOptionMode", value: "OPTION_PRICE_MODE_FIXED" },
      { file: "screens/catalog/OptionGroupEditor.tsx", action: "setOptionAmount" },
      { file: "screens/catalog/Modifiers.tsx", action: "saveGroup" },
    ],
    outcome: { file: "screens/catalog/Modifiers.tsx", mark: "option-group-saved" },
  },
  {
    task: "Change one setting in the Settings area and make it live",
    budget: 6,
    note: "ADR-0323: a setting is saved as authored and made live from «Xem & áp dụng». Six, restated by ADR-0378: the menu heading, the Settings area (the first group is open beside the list on a wide screen), type the value, Lưu, which saves without publishing, open the review from the bar, and Áp dụng thay đổi này on that one row. A setting in another group costs one more click to open it. ADR-0338 accepted the review's click, the step that shows old → new and who saved it before anything goes live.",
    steps: [
      { group: "nav.group.store" },
      { nav: "settingsArea" },
      { file: "screens/settings-area/SettingEditor.tsx", action: "setSettingValue" },
      { file: "screens/settings-area/SettingEditor.tsx", action: "saveSetting" },
      { file: "components/PendingBar.tsx", action: "openReview" },
      { file: "components/pending/SettingsReview.tsx", action: "applyOneSetting" },
    ],
    outcome: { file: "components/pending/SettingsReview.tsx", mark: "setting-applied" },
  },
  {
    task: "Make a channel's prices follow dine-in plus an amount",
    budget: 7,
    note: "ADR-0292: a channel is one rule rather than a price typed per item. Seven: reach the Channel prices tab (three, with the menu heading), add a rule (the first free channel, following dine-in, is chosen for you), choose the adjustment, type it, save. The preview of every item's price on the channel is on the way, not an extra tap. Saving does not publish, which the saved line says.",
    steps: [
      { group: "nav.group.menu" },
      { nav: "catalog" },
      { file: "screens/catalog/CatalogShell.tsx", action: "setTab", value: "priceRules" },
      { file: "screens/catalog/PriceRules.tsx", action: "openAddRule" },
      { file: "screens/catalog/PriceRules.tsx", action: "setRuleMode", value: "PRICE_ADJUST_MODE_PLUS_AMOUNT" },
      { file: "screens/catalog/PriceRules.tsx", action: "setRuleAmount" },
      { file: "screens/catalog/PriceRules.tsx", action: "saveRule" },
    ],
    outcome: { file: "screens/catalog/PriceRules.tsx", mark: "price-rule-saved" },
  },
  {
    task: "Apply everything that is pending",
    budget: 2,
    note: "Two, against D7's publish ceiling of 6: the review from the bar, which the overview shows, and Apply. The review is the step that shows what goes live before it does (ADR-0262).",
    steps: [
      { file: "components/PendingBar.tsx", action: "openReview" },
      { file: "components/PendingBar.tsx", action: "applyAll" },
    ],
    outcome: { file: "components/PendingBar.tsx", mark: "nothing-pending" },
  },
  {
    task: "Correct an issued e-invoice",
    budget: 6,
    note: "Six, against D7's publish ceiling of 6: what it makes is a legal document that is numbered and sent. The menu heading, E-invoices, Correct on the invoice, the amount, Send, and the confirmation that says the correction back before it is made. The kind starts at lowering the invoice; another kind is one more pick.",
    steps: [
      { group: "nav.group.store" },
      { nav: "einvoices" },
      { file: "screens/einvoices/InvoiceList.tsx", action: "openCorrection" },
      { file: "screens/einvoices/InvoiceList.tsx", action: "setTotal" },
      { file: "screens/einvoices/InvoiceList.tsx", action: "askCorrection" },
      { file: "screens/einvoices/InvoiceList.tsx", action: "sendCorrection" },
    ],
    outcome: { file: "screens/einvoices/InvoiceList.tsx", mark: "invoice-corrected" },
  },
  {
    task: "Approve a store's correction request",
    budget: 3,
    note: "Three, against D7's publish ceiling of 6: the menu heading, E-invoices, and Approve on the request's row, which already names the store, the bill, the amount and the reason. The queue opens on what waits, so nothing is filtered first.",
    steps: [
      { group: "nav.group.store" },
      { nav: "einvoices" },
      { file: "screens/einvoices/CorrectionQueue.tsx", action: "decide", value: "approve" },
    ],
    outcome: { file: "screens/einvoices/CorrectionQueue.tsx", mark: "correction-queue-clear" },
  },
  {
    task: "Add a person, give them a role and publish it to the store",
    budget: 9,
    note: "Nine, against D7's create ceiling of 4. It is three acts, and the five over are what they need: the menu heading, a code and a name typed, the role, and the publish, because a role given at one store reaches its till only when the store is published. The person just added is already chosen in the assign form, which removed the search for them. Going lower means one form for the person and the role, or publishing on assign, which is the safeguard and not the overhead.",
    steps: [
      { group: "nav.group.people" },
      { nav: "people" },
      { screen: "people", action: "openCreateEmployee" },
      { screen: "people", action: "setNewCode" },
      { screen: "people", action: "setNewName" },
      { screen: "people", action: "createEmployee" },
      { screen: "people", action: "setAssignRole" },
      { screen: "people", action: "createAssignment" },
      { screen: "people", action: "publish" },
    ],
    outcome: { screen: "people", mark: "people-published" },
  },
  {
    task: "Archive a role",
    budget: 4,
    note: "Four, against D7's publish ceiling of 6: the menu heading, People, Archive on the role's row, and the confirmation, which says that every store where someone holds the role is published at once (ADR-0158 decision 7).",
    steps: [
      { group: "nav.group.people" },
      { nav: "people" },
      { file: "screens/people/RoleStatusButton.tsx", action: "askArchive" },
      { file: "screens/people/RoleStatusButton.tsx", action: "archiveRole" },
    ],
    outcome: { file: "components/role-columns.tsx", mark: "role-archived" },
  },
];
