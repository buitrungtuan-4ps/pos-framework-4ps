// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory catalog and tax-rate stores (ADR-0066).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::catalog::{
    CatalogItem, CatalogStore, CatalogStoreError, Course, DisplayCategory, DisplaySubcategory,
    ItemCategory, ItemListFilter, ItemSort, ItemSubcategory, LayoutButton, Menu, MenuId,
    MenuPlacement, MenuSection, ModifierGroup, TaxClass,
};
use pos_cloud::paging::{Page, PageRequest};
use pos_cloud::tax::{TaxRateEntry, TaxRateStore, TaxRateStoreError};
use pos_cloud::version::{CreateOutcome, UpdateOutcome, Version, Versioned};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{MenuItemId, TenantId};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use crate::{FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, app_all, clock};

#[derive(Default, Clone)]
pub(crate) struct FakeCatalog {
    pub(crate) items: Arc<Mutex<Vec<Versioned<CatalogItem>>>>,
    pub(crate) tax_classes: Arc<Mutex<Vec<Versioned<TaxClass>>>>,
    pub(crate) categories: Arc<Mutex<Vec<Versioned<ItemCategory>>>>,
    subcategories: Arc<Mutex<Vec<Versioned<ItemSubcategory>>>>,
    display_categories: Arc<Mutex<Vec<Versioned<DisplayCategory>>>>,
    display_subcategories: Arc<Mutex<Vec<Versioned<DisplaySubcategory>>>>,
    layout_buttons: Arc<Mutex<Vec<Versioned<LayoutButton>>>>,
    modifier_groups: Arc<Mutex<Vec<Versioned<ModifierGroup>>>>,
    courses: Arc<Mutex<Vec<Versioned<Course>>>>,
    pub(crate) menus: Arc<Mutex<Vec<Versioned<Menu>>>>,
    menu_sections: Arc<Mutex<Vec<Versioned<MenuSection>>>>,
    pub(crate) placements: Arc<Mutex<Vec<Versioned<MenuPlacement>>>>,
    price_rules: Arc<Mutex<Vec<pos_cloud::catalog::MenuPriceRule>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeCatalog {
    /// The fake's stand-in for `xmin` (ADR-0094): a token that changes on every successful write,
    /// which is the only property the seam contract needs.
    pub(crate) fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// The tenant's items, in insertion order — shared by the whole-set and paged reads.
    pub(crate) fn tenant_items(&self, tenant_id: TenantId) -> Vec<Versioned<CatalogItem>> {
        self.items
            .lock()
            .expect("lock")
            .iter()
            .filter(|item| item.record.tenant_id == tenant_id)
            .cloned()
            .collect()
    }

    /// The tenant's items matching `filter`, in the order it asks for — newest-first by default,
    /// with every tie broken on the item id so each order is total (ADR-0098 decision 9).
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
        let mut rows = self.items.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.menu_item_id == item.menu_item_id
                && row.record.tenant_id == item.tenant_id
            {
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
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.tax_class_id == tax_class.tax_class_id
                && row.record.tenant_id == tax_class.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&tax_class.name);
                row.record.status = tax_class.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.item_category_id == category.item_category_id
                && row.record.tenant_id == category.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&category.name);
                row.record.status = category.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.item_subcategory_id == subcategory.item_subcategory_id
                && row.record.tenant_id == subcategory.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&subcategory.name);
                row.record.item_category_id = subcategory.item_category_id;
                row.record.status = subcategory.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.display_category_id == category.display_category_id
                && row.record.tenant_id == category.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&category.name);
                row.record.parent_display_category_id = category.parent_display_category_id;
                row.record.sort = category.sort;
                row.record.status = category.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.display_subcategory_id == subcategory.display_subcategory_id
                && row.record.tenant_id == subcategory.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&subcategory.name);
                row.record.display_category_id = subcategory.display_category_id;
                row.record.status = subcategory.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        for row in rows.iter_mut() {
            if row.record.modifier_group_id == group.modifier_group_id
                && row.record.tenant_id == group.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record = group.clone();
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        // Sorted as the real store sorts it: the order is the entity's meaning, and a fake that
        // handed courses back in insertion order would let a test pass here and fail on Postgres.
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
    ) -> Result<Vec<pos_cloud::catalog::MenuPriceRule>, CatalogStoreError> {
        let mut rules: Vec<pos_cloud::catalog::MenuPriceRule> = self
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

    async fn put_price_rule(
        &self,
        rule: &pos_cloud::catalog::MenuPriceRule,
    ) -> Result<(), CatalogStoreError> {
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
        let mut rows = self.menus.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.menu_id == menu.menu_id && row.record.tenant_id == menu.tenant_id {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&menu.name);
                row.record.parent_menu_id = menu.parent_menu_id;
                row.record.status = menu.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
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
        let mut rows = self.menu_sections.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.menu_section_id == section.menu_section_id
                && row.record.tenant_id == section.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&section.name);
                row.record.sort = section.sort;
                row.record.status = section.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
    }

    async fn create_placement(
        &self,
        placement: &MenuPlacement,
    ) -> Result<CreateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.placements.lock().expect("lock");
        if rows.iter().any(|row| {
            row.record.tenant_id == placement.tenant_id
                && row.record.menu_id == placement.menu_id
                && row.record.menu_item_id == placement.menu_item_id
        }) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push(Versioned::new(placement.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_placement(
        &self,
        placement: &MenuPlacement,
        expected: &Version,
    ) -> Result<UpdateOutcome, CatalogStoreError> {
        let version = self.mint();
        let mut rows = self.placements.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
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
        let mut rows = self.placements.lock().expect("lock");
        let before = rows.len();
        rows.retain(|row| {
            !(row.record.tenant_id == tenant_id
                && row.record.menu_id == menu_id
                && row.record.menu_item_id == menu_item_id)
        });
        Ok(rows.len() != before)
    }
}

/// The main router (for `/admin/login`) and the catalog sub-router, sharing one admin store.
pub(crate) fn catalog_app(admin: FakeAdmin, catalog: FakeCatalog) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::catalog_router(
        catalog,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// A ULID string an operator never types — the routes accept it in the body/path, the fake scopes by
/// it. Distinct constants keep the tenant, a menu, an item and a tax class from colliding.
pub(crate) fn ulid_text(n: u128) -> String {
    Ulid::from_u128(n).to_string()
}

/// An in-memory `TaxRateStore` for the route tests (ADR-0074, Track M4), tenant-scoped like the real
/// adapter; `set` replaces the tenant's rows and leaves other tenants alone.
///
/// `versions` mirrors the `catalog_tax_rate_versions` row (migration 0039): one token per tenant,
/// moved by every applied save, because the rate rows themselves are deleted and reinserted and so
/// have no version that survives one ([ADR-0095](../../../docs/adr/0095-conditional-writes-for-collections.md)).
#[derive(Clone, Default)]
pub(crate) struct FakeTaxRates {
    pub(crate) rows: Arc<Mutex<Vec<(TenantId, TaxRateEntry)>>>,
    pub(crate) versions: Arc<Mutex<HashMap<TenantId, Version>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeTaxRates {
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(format!("tx{next}"))
    }
}

impl TaxRateStore for FakeTaxRates {
    async fn list_tax_rates(
        &self,
        tenant_id: TenantId,
    ) -> Result<(Vec<TaxRateEntry>, Option<Version>), TaxRateStoreError> {
        let entries = self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|(owner, _entry)| *owner == tenant_id)
            .map(|(_owner, entry)| entry.clone())
            .collect();
        let version = self.versions.lock().expect("lock").get(&tenant_id).cloned();
        Ok((entries, version))
    }

    async fn set_tax_rates(
        &self,
        tenant_id: TenantId,
        entries: &[TaxRateEntry],
        expected: Option<&Version>,
    ) -> Result<UpdateOutcome, TaxRateStoreError> {
        let version = self.mint();
        let mut versions = self.versions.lock().expect("lock");
        let refusal = match (versions.get(&tenant_id), expected) {
            (None, None) => None,
            (None, Some(_)) => Some(UpdateOutcome::NotFound),
            (Some(_), None) => Some(UpdateOutcome::VersionMismatch),
            (Some(stored), Some(expected)) => {
                (stored != expected).then_some(UpdateOutcome::VersionMismatch)
            }
        };
        if let Some(refusal) = refusal {
            return Ok(refusal);
        }
        versions.insert(tenant_id, version.clone());
        let mut rows = self.rows.lock().expect("lock");
        rows.retain(|(owner, _entry)| *owner != tenant_id);
        rows.extend(entries.iter().map(|entry| (tenant_id, entry.clone())));
        Ok(UpdateOutcome::Updated(version))
    }
}
