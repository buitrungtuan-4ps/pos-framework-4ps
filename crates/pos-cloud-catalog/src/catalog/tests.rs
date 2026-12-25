// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The catalog seam's domain tests, against an in-memory store.
use std::collections::BTreeMap;
use std::sync::Mutex;

use pos_proto::enums::SalesChannel;
use pos_proto::ids::{MenuItemId, TaxClassId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use super::{
    CatalogItem, CatalogStore, CatalogStoreError, ChannelPrice, Course, DisplayCategory,
    DisplaySubcategory, ItemCategory, ItemListFilter, ItemSort, ItemSubcategory, LayoutButton,
    Menu, MenuId, MenuPlacement, MenuPriceRule, MenuSection, ModifierGroup, TaxClass,
};
use crate::paging::{Page, PageRequest};
use crate::registry::EntityStatus;
use crate::version::{CreateOutcome, UpdateOutcome, Version, Versioned};

/// An in-memory `CatalogStore` for the domain tests here and, later, the compiler's. Tenant-scoped
/// like the real thing; every list filters by tenant so a test can prove isolation.
#[derive(Default)]
struct FakeCatalog {
    items: Mutex<Vec<Versioned<CatalogItem>>>,
    tax_classes: Mutex<Vec<Versioned<TaxClass>>>,
    categories: Mutex<Vec<Versioned<ItemCategory>>>,
    subcategories: Mutex<Vec<Versioned<ItemSubcategory>>>,
    display_categories: Mutex<Vec<Versioned<DisplayCategory>>>,
    display_subcategories: Mutex<Vec<Versioned<DisplaySubcategory>>>,
    layout_buttons: Mutex<Vec<Versioned<LayoutButton>>>,
    modifier_groups: Mutex<Vec<Versioned<ModifierGroup>>>,
    courses: Mutex<Vec<Versioned<Course>>>,
    menus: Mutex<Vec<Versioned<Menu>>>,
    menu_sections: Mutex<Vec<Versioned<MenuSection>>>,
    placements: Mutex<Vec<Versioned<MenuPlacement>>>,
    price_rules: Mutex<Vec<MenuPriceRule>>,
    next_version: Mutex<u64>,
}

impl FakeCatalog {
    /// The fake's stand-in for `xmin` (ADR-0094): a token that changes on every
    /// successful write, which is the only property the seam contract needs.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// The tenant's items, in insertion order.
    ///
    /// Shared by the whole-set and paged reads so the page cannot filter differently from the
    /// set it claims to be a window onto.
    fn tenant_items(&self, tenant_id: TenantId) -> Vec<Versioned<CatalogItem>> {
        self.items
            .lock()
            .expect("lock")
            .iter()
            .filter(|item| item.record.tenant_id == tenant_id)
            .cloned()
            .collect()
    }

    /// The tenant's items that match `filter`, in the order it asks for.
    ///
    /// The fake sorts in memory where store-postgres sorts in SQL, which is what a fake is for.
    /// What both must agree on is *which* rows match and that the order is total — so this
    /// breaks every tie on the item id, exactly as every `ItemSort` fragment does.
    fn filtered_items(
        &self,
        tenant_id: TenantId,
        filter: &ItemListFilter,
    ) -> Vec<Versioned<CatalogItem>> {
        let needle = filter.search.as_ref().map(|text| text.to_lowercase());
        let mut matching: Vec<Versioned<CatalogItem>> = self
            .tenant_items(tenant_id)
            .into_iter()
            .filter(|item| {
                needle.as_ref().is_none_or(|needle| {
                    item.record.name.to_lowercase().contains(needle)
                        || item
                            .record
                            .name_translations
                            .values()
                            .any(|value| value.to_lowercase().contains(needle))
                })
            })
            .collect();
        // Newest-first is insertion order reversed in the fake; the id tiebreaker then makes
        // every order total.
        matching.reverse();
        match filter.sort {
            ItemSort::Newest => {}
            ItemSort::Name => matching.sort_by(|left, right| {
                left.record
                    .name
                    .cmp(&right.record.name)
                    .then_with(|| right.record.menu_item_id.cmp(&left.record.menu_item_id))
            }),
            ItemSort::Status => matching.sort_by(|left, right| {
                left.record
                    .status
                    .as_str()
                    .cmp(right.record.status.as_str())
                    .then_with(|| right.record.menu_item_id.cmp(&left.record.menu_item_id))
            }),
        }
        if filter.descending {
            matching.reverse();
        }
        matching
    }
}

impl CatalogStore for FakeCatalog {
    async fn create_item(&self, item: &CatalogItem) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.items
            .lock()
            .expect("lock")
            .push(Versioned::new(item.clone(), version.clone()));
        Ok(version)
    }

    async fn list_items(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<CatalogItem>>, CatalogStoreError> {
        Ok(self.tenant_items(tenant_id))
    }

    async fn list_items_page(
        &self,
        tenant_id: TenantId,
        page: PageRequest,
        filter: &ItemListFilter,
    ) -> Result<Page<Versioned<CatalogItem>>, CatalogStoreError> {
        let matching = self.filtered_items(tenant_id, filter);
        let total = u32::try_from(matching.len()).unwrap_or(u32::MAX);
        let items = matching
            .into_iter()
            .skip(page.offset() as usize)
            .take(page.limit() as usize)
            .collect();
        Ok(Page::new(items, total))
    }

    async fn update_item(
        &self,
        item: &CatalogItem,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut items = self.items.lock().expect("lock");
        let Some(row) = items.iter_mut().find(|row| {
            row.record.menu_item_id == item.menu_item_id && row.record.tenant_id == item.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&item.name);
        row.record
            .name_translations
            .clone_from(&item.name_translations);
        row.record.tax_class_id = item.tax_class_id;
        row.record.item_category_id = item.item_category_id;
        row.record.item_subcategory_id = item.item_subcategory_id;
        row.record.image_ref = item.image_ref;
        row.record.status = item.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_tax_class(&self, tax_class: &TaxClass) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.tax_classes
            .lock()
            .expect("lock")
            .push(Versioned::new(tax_class.clone(), version.clone()));
        Ok(version)
    }

    async fn list_tax_classes(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<TaxClass>>, CatalogStoreError> {
        Ok(self
            .tax_classes
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_tax_class(
        &self,
        tax_class: &TaxClass,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.tax_classes.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.tax_class_id == tax_class.tax_class_id
                && row.record.tenant_id == tax_class.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&tax_class.name);
        row.record.status = tax_class.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_item_category(
        &self,
        category: &ItemCategory,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.categories
            .lock()
            .expect("lock")
            .push(Versioned::new(category.clone(), version.clone()));
        Ok(version)
    }

    async fn list_item_categories(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<ItemCategory>>, CatalogStoreError> {
        Ok(self
            .categories
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_item_category(
        &self,
        category: &ItemCategory,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.categories.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.item_category_id == category.item_category_id
                && row.record.tenant_id == category.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&category.name);
        row.record.status = category.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_item_subcategory(
        &self,
        subcategory: &ItemSubcategory,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.subcategories
            .lock()
            .expect("lock")
            .push(Versioned::new(subcategory.clone(), version.clone()));
        Ok(version)
    }

    async fn list_item_subcategories(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<ItemSubcategory>>, CatalogStoreError> {
        Ok(self
            .subcategories
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_item_subcategory(
        &self,
        subcategory: &ItemSubcategory,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.subcategories.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.item_subcategory_id == subcategory.item_subcategory_id
                && row.record.tenant_id == subcategory.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&subcategory.name);
        row.record.item_category_id = subcategory.item_category_id;
        row.record.status = subcategory.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_display_category(
        &self,
        category: &DisplayCategory,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.display_categories
            .lock()
            .expect("lock")
            .push(Versioned::new(category.clone(), version.clone()));
        Ok(version)
    }

    async fn list_display_categories(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<DisplayCategory>>, CatalogStoreError> {
        Ok(self
            .display_categories
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_display_category(
        &self,
        category: &DisplayCategory,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.display_categories.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.display_category_id == category.display_category_id
                && row.record.tenant_id == category.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&category.name);
        row.record.parent_display_category_id = category.parent_display_category_id;
        row.record.sort = category.sort;
        row.record.status = category.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_display_subcategory(
        &self,
        subcategory: &DisplaySubcategory,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.display_subcategories
            .lock()
            .expect("lock")
            .push(Versioned::new(subcategory.clone(), version.clone()));
        Ok(version)
    }

    async fn list_display_subcategories(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<DisplaySubcategory>>, CatalogStoreError> {
        Ok(self
            .display_subcategories
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_display_subcategory(
        &self,
        subcategory: &DisplaySubcategory,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.display_subcategories.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.display_subcategory_id == subcategory.display_subcategory_id
                && row.record.tenant_id == subcategory.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&subcategory.name);
        row.record.display_category_id = subcategory.display_category_id;
        row.record.status = subcategory.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_layout_button(
        &self,
        button: &LayoutButton,
    ) -> Result<CreateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.layout_buttons.lock().expect("lock");
        if rows.iter().any(|row| {
            row.record.tenant_id == button.tenant_id
                && row.record.sales_channel == button.sales_channel
                && row.record.menu_item_id == button.menu_item_id
        }) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push(Versioned::new(button.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_layout_button(
        &self,
        button: &LayoutButton,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.layout_buttons.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.tenant_id == button.tenant_id
                && row.record.sales_channel == button.sales_channel
                && row.record.menu_item_id == button.menu_item_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = button.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn list_layout_buttons(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<LayoutButton>>, CatalogStoreError> {
        Ok(self
            .layout_buttons
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn remove_layout_button(
        &self,
        tenant_id: TenantId,
        sales_channel: Open<SalesChannel>,
        menu_item_id: MenuItemId,
    ) -> Result<bool, CatalogStoreError> {
        let mut rows = self.layout_buttons.lock().expect("lock");
        let before = rows.len();
        rows.retain(|row| {
            !(row.record.tenant_id == tenant_id
                && row.record.sales_channel == sales_channel
                && row.record.menu_item_id == menu_item_id)
        });
        Ok(rows.len() != before)
    }

    async fn create_modifier_group(
        &self,
        group: &ModifierGroup,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.modifier_groups
            .lock()
            .expect("lock")
            .push(Versioned::new(group.clone(), version.clone()));
        Ok(version)
    }

    async fn list_modifier_groups(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<ModifierGroup>>, CatalogStoreError> {
        Ok(self
            .modifier_groups
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_modifier_group(
        &self,
        group: &ModifierGroup,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.modifier_groups.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.modifier_group_id == group.modifier_group_id
                && row.record.tenant_id == group.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = group.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_course(&self, course: &Course) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.courses
            .lock()
            .expect("lock")
            .push(Versioned::new(course.clone(), version.clone()));
        Ok(version)
    }

    async fn list_courses(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<Course>>, CatalogStoreError> {
        // Sorted here as the real store sorts it, because the order *is* the entity's meaning:
        // a fake that handed courses back in insertion order would let a caller pass a test it
        // would fail against Postgres.
        let mut rows: Vec<Versioned<Course>> = self
            .courses
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id)
            .cloned()
            .collect();
        rows.sort_by_key(|row| (row.record.sort, row.record.course_id));
        Ok(rows)
    }

    async fn update_course(
        &self,
        course: &Course,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.courses.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.course_id == course.course_id && row.record.tenant_id == course.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = course.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn list_price_rules(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<MenuPriceRule>, CatalogStoreError> {
        let mut rules: Vec<MenuPriceRule> = self
            .price_rules
            .lock()
            .expect("lock")
            .iter()
            .filter(|rule| rule.tenant_id == tenant_id)
            .cloned()
            .collect();
        rules.sort_by(|a, b| {
            (a.menu_id, a.sales_channel.as_wire(), &a.price_list_code).cmp(&(
                b.menu_id,
                b.sales_channel.as_wire(),
                &b.price_list_code,
            ))
        });
        Ok(rules)
    }

    async fn put_price_rule(&self, rule: &MenuPriceRule) -> Result<(), CatalogStoreError> {
        let mut rules = self.price_rules.lock().expect("lock");
        rules.retain(|held| !held.same_key(rule));
        rules.push(rule.clone());
        Ok(())
    }

    async fn delete_price_rule(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
        sales_channel: &str,
        price_list_code: Option<&pos_proto::menu::PriceListCode>,
    ) -> Result<bool, CatalogStoreError> {
        let mut rules = self.price_rules.lock().expect("lock");
        let before = rules.len();
        rules.retain(|held| {
            !(held.tenant_id == tenant_id
                && held.menu_id == menu_id
                && held.sales_channel.as_wire() == sales_channel
                && held.price_list_code.as_ref() == price_list_code)
        });
        Ok(rules.len() != before)
    }

    async fn create_menu(&self, menu: &Menu) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.menus
            .lock()
            .expect("lock")
            .push(Versioned::new(menu.clone(), version.clone()));
        Ok(version)
    }

    async fn list_menus(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<Menu>>, CatalogStoreError> {
        Ok(self
            .menus
            .lock()
            .expect("lock")
            .iter()
            .filter(|menu| menu.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_menu(
        &self,
        menu: &Menu,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut menus = self.menus.lock().expect("lock");
        let Some(row) = menus.iter_mut().find(|row| {
            row.record.menu_id == menu.menu_id && row.record.tenant_id == menu.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&menu.name);
        row.record.parent_menu_id = menu.parent_menu_id;
        row.record.status = menu.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_menu_section(
        &self,
        section: &MenuSection,
    ) -> Result<Version, CatalogStoreError> {
        let version = self.mint();
        self.menu_sections
            .lock()
            .expect("lock")
            .push(Versioned::new(section.clone(), version.clone()));
        Ok(version)
    }

    async fn list_menu_sections(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
    ) -> Result<Vec<Versioned<MenuSection>>, CatalogStoreError> {
        Ok(self
            .menu_sections
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id && row.record.menu_id == menu_id)
            .cloned()
            .collect())
    }

    async fn update_menu_section(
        &self,
        section: &MenuSection,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut sections = self.menu_sections.lock().expect("lock");
        let Some(row) = sections.iter_mut().find(|row| {
            row.record.menu_section_id == section.menu_section_id
                && row.record.tenant_id == section.tenant_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record.name.clone_from(&section.name);
        row.record.sort = section.sort;
        row.record.status = section.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn create_placement(
        &self,
        placement: &MenuPlacement,
    ) -> Result<CreateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut placements = self.placements.lock().expect("lock");
        if placements.iter().any(|row| {
            row.record.tenant_id == placement.tenant_id
                && row.record.menu_id == placement.menu_id
                && row.record.menu_item_id == placement.menu_item_id
        }) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        placements.push(Versioned::new(placement.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_placement(
        &self,
        placement: &MenuPlacement,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut placements = self.placements.lock().expect("lock");
        let Some(row) = placements.iter_mut().find(|row| {
            row.record.tenant_id == placement.tenant_id
                && row.record.menu_id == placement.menu_id
                && row.record.menu_item_id == placement.menu_item_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = placement.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn list_placements(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
    ) -> Result<Vec<Versioned<MenuPlacement>>, CatalogStoreError> {
        Ok(self
            .placements
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant_id && row.record.menu_id == menu_id)
            .cloned()
            .collect())
    }

    async fn remove_placement(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
        menu_item_id: MenuItemId,
    ) -> Result<bool, CatalogStoreError> {
        let mut placements = self.placements.lock().expect("lock");
        let before = placements.len();
        placements.retain(|row| {
            !(row.record.tenant_id == tenant_id
                && row.record.menu_id == menu_id
                && row.record.menu_item_id == menu_item_id)
        });
        Ok(placements.len() != before)
    }
}

fn tenant(n: u128) -> TenantId {
    TenantId::new(Ulid::from_u128(n))
}

fn item_id(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(n))
}

fn menu_id(n: u128) -> MenuId {
    MenuId::new(Ulid::from_u128(n))
}

fn tax_class(n: u128) -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(n))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn item(tenant_n: u128, id_n: u128, name: &str) -> CatalogItem {
    CatalogItem {
        menu_item_id: item_id(id_n),
        tenant_id: tenant(tenant_n),
        name: name.to_owned(),
        name_translations: BTreeMap::new(),
        tax_class_id: tax_class(1),
        item_category_id: None,
        item_subcategory_id: None,
        course_id: None,
        image_ref: None,
        status: EntityStatus::Active,
        codes: pos_proto::item_codes::ItemCodes::default(),
        combo: crate::catalog::ItemCombo::default(),
    }
}

/// A page of items, with `filter`'s defaults unless stated.
async fn page_of(
    store: &FakeCatalog,
    tenant_n: u128,
    limit: u32,
    offset: u32,
    filter: &ItemListFilter,
) -> Page<Versioned<CatalogItem>> {
    store
        .list_items_page(
            tenant(tenant_n),
            PageRequest::new(limit, offset).expect("in range"),
            filter,
        )
        .await
        .expect("page")
}

#[tokio::test]
async fn a_search_narrows_the_rows_and_the_total_together() {
    // The property a pager over a search depends on: `total` must count what matched, not the
    // tenant's whole master. A total taken from the unfiltered table would offer pages the
    // search cannot fill, and the operator would page into emptiness.
    let store = FakeCatalog::default();
    for (id, name) in [(500, "Margherita"), (501, "Marinara"), (502, "Tiramisu")] {
        store.create_item(&item(1, id, name)).await.expect("create");
    }

    let filter = ItemListFilter {
        search: Some("mari".to_owned()),
        ..ItemListFilter::default()
    };
    let page = page_of(&store, 1, 10, 0, &filter).await;
    assert_eq!(page.total, 1, "the total counts the match, not the master");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items.first().expect("row").record.name, "Marinara");

    // Case-insensitive, and a substring rather than a prefix.
    let anywhere = ItemListFilter {
        search: Some("RAMIS".to_owned()),
        ..ItemListFilter::default()
    };
    assert_eq!(page_of(&store, 1, 10, 0, &anywhere).await.total, 1);
}

#[tokio::test]
async fn a_search_matches_a_per_locale_name_not_only_the_primary_one() {
    // ADR-0074 exists because operators work in Vietnamese. A search that read only `name`
    // would fail exactly the person the translations were added for.
    let store = FakeCatalog::default();
    let mut translated = item(1, 500, "Margherita");
    translated
        .name_translations
        .insert("vi".to_owned(), "Bánh Margherita".to_owned());
    store.create_item(&translated).await.expect("create");
    store
        .create_item(&item(1, 501, "Tiramisu"))
        .await
        .expect("create");

    let filter = ItemListFilter {
        search: Some("bánh".to_owned()),
        ..ItemListFilter::default()
    };
    let page = page_of(&store, 1, 10, 0, &filter).await;
    assert_eq!(page.total, 1, "the Vietnamese name is searched too");
    assert_eq!(page.items.first().expect("row").record.name, "Margherita");
}

#[tokio::test]
async fn a_blank_search_is_absence_and_not_a_search_for_nothing() {
    let store = FakeCatalog::default();
    store
        .create_item(&item(1, 500, "Margherita"))
        .await
        .expect("create");
    let blank = ItemListFilter {
        search: Some(String::new()),
        ..ItemListFilter::default()
    };
    assert_eq!(
        page_of(&store, 1, 10, 0, &blank).await.total,
        1,
        "an empty needle matches every row, which is the same answer as no search",
    );
}

#[tokio::test]
async fn every_sort_the_route_offers_is_total_so_pages_partition_the_set() {
    // The property decision 9 is about, applied to each sort rather than only the default: two
    // items sharing a sort key must still fall on exactly one page each. Here every item has the
    // same name, so the whole order rests on the tiebreaker.
    let store = FakeCatalog::default();
    for id in 500..506 {
        store
            .create_item(&item(1, id, "Margherita"))
            .await
            .expect("create");
    }

    for sort in [ItemSort::Newest, ItemSort::Name, ItemSort::Status] {
        for descending in [false, true] {
            let filter = ItemListFilter {
                search: None,
                sort,
                descending,
            };
            let mut seen = Vec::new();
            for offset in [0, 2, 4] {
                let page = page_of(&store, 1, 2, offset, &filter).await;
                assert_eq!(page.total, 6);
                seen.extend(page.items.into_iter().map(|row| row.record.menu_item_id));
            }
            let mut unique = seen.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(
                unique.len(),
                6,
                "{} {} pages every item exactly once; got {seen:?}",
                sort.as_token(),
                if descending {
                    "descending"
                } else {
                    "ascending"
                },
            );
        }
    }
}

#[tokio::test]
async fn reversing_a_sort_reverses_the_page_rather_than_reordering_it() {
    let store = FakeCatalog::default();
    for (id, name) in [(500, "Anchovy"), (501, "Margherita"), (502, "Zucchini")] {
        store.create_item(&item(1, id, name)).await.expect("create");
    }
    let names = |page: Page<Versioned<CatalogItem>>| -> Vec<String> {
        page.items.into_iter().map(|row| row.record.name).collect()
    };

    let ascending = ItemListFilter {
        search: None,
        sort: ItemSort::Name,
        descending: false,
    };
    let descending = ItemListFilter {
        search: None,
        sort: ItemSort::Name,
        descending: true,
    };
    let forward = names(page_of(&store, 1, 10, 0, &ascending).await);
    assert_eq!(forward, ["Anchovy", "Margherita", "Zucchini"]);
    let mut backward = names(page_of(&store, 1, 10, 0, &descending).await);
    backward.reverse();
    assert_eq!(
        backward, forward,
        "descending is the reverse of ascending, not a different order sharing a first column",
    );
}

#[tokio::test]
async fn a_sort_token_round_trips_and_an_unknown_one_is_not_read_as_a_default() {
    for sort in [ItemSort::Newest, ItemSort::Name, ItemSort::Status] {
        assert_eq!(
            ItemSort::from_token(sort.as_token()),
            Some(sort),
            "every token this type prints is a token it reads",
        );
    }
    assert_eq!(
        ItemSort::from_token("price"),
        None,
        "an unoffered field is refused at the seam, not silently answered with the default",
    );
    assert_eq!(
        ItemSort::tokens().len(),
        3,
        "the list the refusal shows a caller covers every variant",
    );
}

#[tokio::test]
async fn items_are_created_listed_and_updated_within_a_tenant() {
    let store = FakeCatalog::default();
    store
        .create_item(&item(1, 500, "Margherita"))
        .await
        .expect("create");
    store
        .create_item(&item(1, 501, "Marinara"))
        .await
        .expect("create");
    store
        .create_item(&item(2, 999, "Someone else's"))
        .await
        .expect("create");

    let mine = store.list_items(tenant(1)).await.expect("list");
    assert_eq!(mine.len(), 2, "another tenant's item is not listed");

    let renamed = CatalogItem {
        name: "Margherita (classic)".to_owned(),
        ..item(1, 500, "unused")
    };
    // The version the row was read at is what makes the write conditional (ADR-0094); an update
    // against a version the row no longer holds is refused rather than applied.
    let at = mine
        .iter()
        .find(|row| row.record.menu_item_id == item_id(500))
        .expect("present")
        .etag
        .clone();
    // The token itself is opaque — asserting a particular one would couple this to the fake's
    // counter, which is exactly what the seam says a caller may not do. What matters is that the
    // write applied and came back with *a* version.
    assert!(matches!(
        store.update_item(&renamed, &at).await.expect("update"),
        UpdateOutcome::Updated(_),
    ));
    let found = store
        .list_items(tenant(1))
        .await
        .expect("list")
        .into_iter()
        .find(|row| row.record.menu_item_id == item_id(500))
        .expect("present");
    assert_eq!(found.record.name, "Margherita (classic)");
    assert_ne!(found.etag, at, "an applied update moves the version");

    // Replaying the version just replaced is the lost update, refused.
    assert_eq!(
        store.update_item(&renamed, &at).await.expect("update"),
        UpdateOutcome::VersionMismatch,
    );

    // An unknown id updates nothing, and says so differently.
    assert_eq!(
        store
            .update_item(&item(1, 12345, "ghost"), &at)
            .await
            .expect("update"),
        UpdateOutcome::NotFound,
    );
}

#[tokio::test]
async fn a_menu_can_inherit_from_a_parent() {
    let store = FakeCatalog::default();
    let standard = Menu {
        menu_id: menu_id(10),
        tenant_id: tenant(1),
        name: "Standard".to_owned(),
        parent_menu_id: None,
        status: EntityStatus::Active,
    };
    let grab = Menu {
        menu_id: menu_id(11),
        tenant_id: tenant(1),
        name: "Grab".to_owned(),
        parent_menu_id: Some(menu_id(10)),
        status: EntityStatus::Active,
    };
    store.create_menu(&standard).await.expect("create");
    store.create_menu(&grab).await.expect("create");

    let menus = store.list_menus(tenant(1)).await.expect("list");
    assert_eq!(menus.len(), 2);
    let child = menus
        .iter()
        .find(|m| m.record.menu_id == menu_id(11))
        .expect("present");
    assert_eq!(
        child.record.parent_menu_id,
        Some(menu_id(10)),
        "the inheritance edge is stored"
    );
}

#[tokio::test]
async fn a_placement_create_refuses_a_pair_already_on_the_menu_and_a_reprice_needs_its_version() {
    let store = FakeCatalog::default();
    let placement = |price: i64| MenuPlacement {
        tenant_id: tenant(1),
        menu_id: menu_id(10),
        menu_item_id: item_id(500),
        menu_section_id: None,
        prices: vec![ChannelPrice {
            sales_channel: Open::from_known(SalesChannel::DineIn),
            unit_price: vnd(price),
        }],
        available: true,
        availability: Vec::new(),
        list_prices: Vec::new(),
    };
    let first = match store
        .create_placement(&placement(150_000))
        .await
        .expect("create")
    {
        CreateOutcome::Created(version) => version,
        CreateOutcome::AlreadyExists => panic!("the pair was free"),
    };

    // A placement's identity is the caller-supplied `(menu, item)` pair, so before ADR-0095 split
    // this seam a second "add this item to the menu" silently repriced the one already on it —
    // and because the per-channel prices are the price-change journal (ADR-0069, G2), the
    // overwrite was recorded as a set with no `before` to compare against. Now it is refused.
    assert_eq!(
        store
            .create_placement(&placement(160_000))
            .await
            .expect("the comparison must not raise"),
        CreateOutcome::AlreadyExists
    );
    let rows = store
        .list_placements(tenant(1), menu_id(10))
        .await
        .expect("list");
    assert_eq!(rows.len(), 1, "a refused create adds no row");
    let row = rows.first().expect("one placement");
    assert_eq!(
        row.record.prices.first().expect("one price").unit_price,
        vnd(150_000),
        "and does not reprice the placement it refused to overwrite"
    );
    assert_eq!(
        row.etag, first,
        "the list carries the version, which is where a reprice gets the token it must send"
    );

    // The reprice goes through update, at the version the read carried.
    let repriced = match store
        .update_placement(&placement(160_000), &first)
        .await
        .expect("the update")
    {
        UpdateOutcome::Updated(version) => version,
        other => panic!("expected the reprice to apply, got {other:?}"),
    };
    let rows = store
        .list_placements(tenant(1), menu_id(10))
        .await
        .expect("list again");
    assert_eq!(rows.len(), 1, "an update does not add a row");
    let row = rows.first().expect("one placement");
    assert_eq!(
        row.record.prices.first().expect("one price").unit_price,
        vnd(160_000)
    );
    assert_eq!(row.etag, repriced, "and the version moves with the write");

    // Replaying the spent version is the lost update, refused.
    assert_eq!(
        store
            .update_placement(&placement(170_000), &first)
            .await
            .expect("the comparison must not raise"),
        UpdateOutcome::VersionMismatch
    );

    assert!(
        store
            .remove_placement(tenant(1), menu_id(10), item_id(500))
            .await
            .expect("remove")
    );
    assert!(
        store
            .list_placements(tenant(1), menu_id(10))
            .await
            .expect("list")
            .is_empty()
    );
    assert!(
        !store
            .remove_placement(tenant(1), menu_id(10), item_id(500))
            .await
            .expect("remove"),
        "removing an absent placement changes nothing"
    );

    // And the pair is free again, so a create at it now succeeds.
    assert!(matches!(
        store
            .create_placement(&placement(150_000))
            .await
            .expect("create after the remove"),
        CreateOutcome::Created(_)
    ));
}

#[test]
fn availability_windows_name_a_weekday_minutes_within_a_day_and_a_span() {
    use crate::catalog::availability_violations;
    use pos_proto::campaign::PublishedSchedule;
    let window = |days: u8, start_minute: u16, end_minute: u16| PublishedSchedule {
        days,
        start_minute,
        end_minute,
    };
    assert!(availability_violations(&[]).is_empty());
    assert!(
        availability_violations(&[window(0b001_1111, 360, 660), window(0b110_0000, 1_320, 120)])
            .is_empty()
    );
    assert_eq!(availability_violations(&[window(0, 360, 660)]).len(), 1);
    assert_eq!(
        availability_violations(&[window(0b1000_0000, 360, 660)]).len(),
        1
    );
    assert_eq!(availability_violations(&[window(1, 360, 1_440)]).len(), 1);
    assert_eq!(availability_violations(&[window(1, 600, 600)]).len(), 1);
    assert_eq!(availability_violations(&[window(1, 0, 60); 15]).len(), 1);
}
