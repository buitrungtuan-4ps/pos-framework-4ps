// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory inventory store (ADR-0079, ADR-0095).

use std::sync::{Arc, Mutex};

use pos_cloud::inventory::{InventoryStore, InventoryStoreError};
use pos_cloud::version::{CreateOutcome, UpdateOutcome, Version, Versioned};
use pos_proto::ids::{IngredientId, MenuItemId, SupplierId, TenantId};
use pos_proto::inventory::{PublishedIngredient, PublishedRecipe, PublishedSupplier};

/// An in-memory `InventoryStore` for the route tests.
///
/// Tenant-scoped and version-carrying like the real thing, because that is exactly what the routes
/// under test depend on: a create refuses a taken key, an update applies only at the version a read
/// handed back, and the list is where a caller obtains it.
#[derive(Default, Clone)]
pub(crate) struct FakeInventory {
    ingredients: Arc<Mutex<Vec<Versioned<PublishedIngredient>>>>,
    recipes: Arc<Mutex<Vec<Versioned<PublishedRecipe>>>>,
    suppliers: Arc<Mutex<Vec<Versioned<PublishedSupplier>>>>,
    next_version: Arc<Mutex<u64>>,
    /// Which reads the routes actually made, in order.
    ///
    /// The read-one seam is invisible to every behavioural assertion in this file:
    /// `get_ingredient` and `list_ingredients().find(…)` return the same record, so the route tests
    /// passed before it existed and would pass again if a handler regressed to scanning the list.
    /// What differs is the *work* — the list read carries the tenant's whole catalogue of that kind
    /// out of the database on every read, edit and delete of one row. This log is what makes the
    /// difference assertable rather than a claim in a commit message.
    reads: Arc<Mutex<Vec<&'static str>>>,
}

impl FakeInventory {
    /// The fake's stand-in for `xmin` (ADR-0094): a token that changes on every successful write.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// Records that a route made this read.
    fn note(&self, read: &'static str) {
        self.reads.lock().expect("lock").push(read);
    }

    /// Empties the log and returns what it held, so one test can check several routes.
    pub(crate) fn taken_reads(&self) -> Vec<&'static str> {
        core::mem::take(&mut *self.reads.lock().expect("lock"))
    }
}

impl InventoryStore for FakeInventory {
    async fn list_ingredients(
        &self,
        _tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedIngredient>>, InventoryStoreError> {
        self.note("list_ingredients");
        Ok(self.ingredients.lock().expect("lock").clone())
    }

    async fn get_ingredient(
        &self,
        _tenant_id: TenantId,
        ingredient_id: IngredientId,
    ) -> Result<Option<Versioned<PublishedIngredient>>, InventoryStoreError> {
        self.note("get_ingredient");
        Ok(self
            .ingredients
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.record.id == ingredient_id)
            .cloned())
    }

    async fn create_ingredient(
        &self,
        _tenant_id: TenantId,
        ingredient: &PublishedIngredient,
    ) -> Result<CreateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.ingredients.lock().expect("lock");
        if rows.iter().any(|row| row.record.id == ingredient.id) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push(Versioned::new(ingredient.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_ingredient(
        &self,
        _tenant_id: TenantId,
        ingredient: &PublishedIngredient,
        expected: &Version,
    ) -> Result<UpdateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.ingredients.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| row.record.id == ingredient.id) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = ingredient.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn delete_ingredient(
        &self,
        _tenant_id: TenantId,
        ingredient_id: IngredientId,
    ) -> Result<(), InventoryStoreError> {
        self.ingredients
            .lock()
            .expect("lock")
            .retain(|row| row.record.id != ingredient_id);
        Ok(())
    }

    async fn list_recipes(
        &self,
        _tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedRecipe>>, InventoryStoreError> {
        self.note("list_recipes");
        Ok(self.recipes.lock().expect("lock").clone())
    }

    async fn get_recipe(
        &self,
        _tenant_id: TenantId,
        item: MenuItemId,
    ) -> Result<Option<Versioned<PublishedRecipe>>, InventoryStoreError> {
        self.note("get_recipe");
        Ok(self
            .recipes
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.record.item == item)
            .cloned())
    }

    async fn create_recipe(
        &self,
        _tenant_id: TenantId,
        recipe: &PublishedRecipe,
    ) -> Result<CreateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.recipes.lock().expect("lock");
        if rows.iter().any(|row| row.record.item == recipe.item) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push(Versioned::new(recipe.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_recipe(
        &self,
        _tenant_id: TenantId,
        recipe: &PublishedRecipe,
        expected: &Version,
    ) -> Result<UpdateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.recipes.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| row.record.item == recipe.item) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = recipe.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn delete_recipe(
        &self,
        _tenant_id: TenantId,
        item: MenuItemId,
    ) -> Result<(), InventoryStoreError> {
        self.recipes
            .lock()
            .expect("lock")
            .retain(|row| row.record.item != item);
        Ok(())
    }

    async fn list_suppliers(
        &self,
        _tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedSupplier>>, InventoryStoreError> {
        self.note("list_suppliers");
        Ok(self.suppliers.lock().expect("lock").clone())
    }

    async fn get_supplier(
        &self,
        _tenant_id: TenantId,
        supplier_id: SupplierId,
    ) -> Result<Option<Versioned<PublishedSupplier>>, InventoryStoreError> {
        self.note("get_supplier");
        Ok(self
            .suppliers
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.record.id == supplier_id)
            .cloned())
    }

    async fn create_supplier(
        &self,
        _tenant_id: TenantId,
        supplier: &PublishedSupplier,
    ) -> Result<CreateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.suppliers.lock().expect("lock");
        if rows.iter().any(|row| row.record.id == supplier.id) {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push(Versioned::new(supplier.clone(), version.clone()));
        Ok(CreateOutcome::Created(version))
    }

    async fn update_supplier(
        &self,
        _tenant_id: TenantId,
        supplier: &PublishedSupplier,
        expected: &Version,
    ) -> Result<UpdateOutcome, InventoryStoreError> {
        let version = self.mint();
        let mut rows = self.suppliers.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| row.record.id == supplier.id) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = supplier.clone();
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn delete_supplier(
        &self,
        _tenant_id: TenantId,
        supplier_id: SupplierId,
    ) -> Result<(), InventoryStoreError> {
        self.suppliers
            .lock()
            .expect("lock")
            .retain(|row| row.record.id != supplier_id);
        Ok(())
    }
}
