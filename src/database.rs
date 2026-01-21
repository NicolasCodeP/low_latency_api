use parking_lot::RwLock;
use rkyv::{
    AlignedVec, Archive, Deserialize, archived_root,
    ser::{Serializer, serializers::AllocSerializer},
};
use serde_json;
use std::{collections::HashMap, fs, path::Path, sync::Arc};

use crate::models::{ApiError, Product, ProductQuery};

/// In-memory database that stores products with zero-copy rkyv serialization
pub struct Database {
    /// Products stored in rkyv serialized format for zero-copy access
    products_archived: Arc<RwLock<AlignedVec>>,
    /// Index for fast lookups by ID
    product_index: Arc<RwLock<HashMap<String, usize>>>,
    /// Total count of products
    total_products: Arc<RwLock<usize>>,
}

impl Database {
    /// Create a new empty database
    pub fn new() -> Self {
        Self {
            products_archived: Arc::new(RwLock::new(AlignedVec::new())),
            product_index: Arc::new(RwLock::new(HashMap::new())),
            total_products: Arc::new(RwLock::new(0)),
        }
    }

    /// Load products from a JSON file and serialize them with rkyv
    pub fn load_from_json<P: AsRef<Path>>(&self, path: P) -> Result<(), ApiError> {
        let json_content = fs::read_to_string(path)
            .map_err(|e| ApiError::DatabaseError(format!("Failed to read JSON file: {}", e)))?;

        let products: Vec<Product> = serde_json::from_str(&json_content)
            .map_err(|e| ApiError::SerializationError(format!("Failed to parse JSON: {}", e)))?;

        self.load_products(products)
    }

    /// Load products from a vector and serialize them with rkyv
    pub fn load_products(&self, products: Vec<Product>) -> Result<(), ApiError> {
        // Serialize the entire vector with rkyv
        let mut serializer = AllocSerializer::<0>::default();

        // Serialize the entire vector as a single unit
        serializer.serialize_value(&products).map_err(|e| {
            ApiError::SerializationError(format!("Failed to serialize products vector: {}", e))
        })?;

        let serialized_data = serializer.into_serializer().into_inner();

        // Update the archived data
        *self.products_archived.write() = serialized_data;
        *self.total_products.write() = products.len();

        // Build index mapping IDs to positions
        let mut index = HashMap::new();
        for (i, product) in products.iter().enumerate() {
            index.insert(product.id.clone(), i);
        }
        *self.product_index.write() = index;

        Ok(())
    }

    /// Save the current database to disk using rkyv format
    pub fn save_to_disk<P: AsRef<Path>>(&self, path: P) -> Result<(), ApiError> {
        let data = self.products_archived.read();
        fs::write(path, &**data)
            .map_err(|e| ApiError::DatabaseError(format!("Failed to write to disk: {}", e)))
    }

    /// Export products to a JSON file
    pub fn export_to_json<P: AsRef<Path>>(&self, path: P) -> Result<(), ApiError> {
        let data = self.products_archived.read();
        let archived = unsafe { archived_root::<Vec<Product>>(&data) };

        // Deserialize all products
        let mut products = Vec::with_capacity(archived.len());
        for archived_product in archived.iter() {
            let product: Product = archived_product
                .deserialize(&mut rkyv::Infallible)
                .map_err(|e| {
                    ApiError::DeserializationError(format!("Failed to deserialize product: {}", e))
                })?;
            products.push(product);
        }

        // Serialize to JSON with pretty formatting
        let json_content = serde_json::to_string_pretty(&products)
            .map_err(|e| ApiError::SerializationError(format!("Failed to serialize to JSON: {}", e)))?;

        fs::write(path, json_content)
            .map_err(|e| ApiError::DatabaseError(format!("Failed to write JSON file: {}", e)))
    }

    /// Load database from rkyv serialized file
    pub fn load_from_rkyv<P: AsRef<Path>>(&self, path: P) -> Result<(), ApiError> {
        let data = fs::read(path)
            .map_err(|e| ApiError::DatabaseError(format!("Failed to read rkyv file: {}", e)))?;

        let mut aligned_vec = AlignedVec::new();
        aligned_vec.extend_from_slice(&data);

        // Get archived data (unsafe - assumes data is valid)
        let archived = unsafe { archived_root::<Vec<Product>>(&aligned_vec) };

        // Rebuild index
        let mut index = HashMap::new();
        for (i, product) in archived.iter().enumerate() {
            let id = product.id.as_str();
            index.insert(id.to_string(), i);
        }

        // Store the length before moving aligned_vec
        let archived_len = archived.len();

        *self.products_archived.write() = aligned_vec;
        *self.total_products.write() = archived_len;
        *self.product_index.write() = index;

        Ok(())
    }

    /// Get a product by ID with zero-copy deserialization
    pub fn get_product(&self, id: String) -> Option<Product> {
        let index = self.product_index.read().get(&id).copied()?;
        let data = self.products_archived.read();

        // Get the archived product (zero-copy)
        let archived = unsafe { archived_root::<Vec<Product>>(&data) };
        let archived_product = archived.get(index)?;

        // Deserialize on demand
        Some(archived_product.deserialize(&mut rkyv::Infallible).ok()?)
    }

    /// Get all products with optional filtering and pagination
    pub fn get_products(&self, query: &ProductQuery) -> Result<(Vec<Product>, u64), ApiError> {
        let data = self.products_archived.read();
        let archived = unsafe { archived_root::<Vec<Product>>(&data) };
        let total = archived.len();

        let page = query.page.unwrap_or(1);
        let page_size = query.page_size.unwrap_or(20);
        let start_idx = ((page - 1) as usize) * page_size as usize;

        if start_idx >= total {
            return Ok((Vec::new(), total as u64));
        }

        let end_idx = std::cmp::min(start_idx + page_size as usize, total);

        let mut filtered_products = Vec::new();

        for i in start_idx..end_idx {
            if let Some(archived_product) = archived.get(i) {
                // Apply filters
                if self.matches_query(archived_product, query) {
                    let product = archived_product
                        .deserialize(&mut rkyv::Infallible)
                        .map_err(|e| {
                            ApiError::DeserializationError(format!(
                                "Failed to deserialize product: {}",
                                e
                            ))
                        })?;
                    filtered_products.push(product);
                }
            }
        }

        Ok((filtered_products, total as u64))
    }

    /// Check if an archived product matches the query criteria
    fn matches_query(
        &self,
        archived_product: &<Product as Archive>::Archived,
        query: &ProductQuery,
    ) -> bool {
        // Check category filter
        if let Some(ref category) = query.category {
            if archived_product.category.as_str() != category {
                return false;
            }
        }

        // Check price range
        if let Some(min_price) = query.min_price {
            if archived_product.price < min_price {
                return false;
            }
        }

        if let Some(max_price) = query.max_price {
            if archived_product.price > max_price {
                return false;
            }
        }

        // Check stock status
        if let Some(in_stock) = query.in_stock {
            if archived_product.in_stock != in_stock {
                return false;
            }
        }

        // Check tags (if any tag matches)
        if let Some(ref tags) = query.tags {
            if !tags
                .iter()
                .any(|tag| archived_product.tags.iter().any(|t| t.as_str() == tag))
            {
                return false;
            }
        }

        // Check search term
        if let Some(ref search) = query.search {
            let search_lower = search.to_lowercase();
            if !archived_product
                .name
                .as_str()
                .to_lowercase()
                .contains(&search_lower)
                && !archived_product
                    .description
                    .as_str()
                    .to_lowercase()
                    .contains(&search_lower)
            {
                return false;
            }
        }

        true
    }

    /// Get total number of products
    pub fn total_products(&self) -> usize {
        *self.total_products.read()
    }

    /// Generate sample data for testing
    pub fn generate_sample_data(&self, count: usize) -> Result<(), ApiError> {
        use rand::Rng;
        use rand::distributions::Alphanumeric;

        let mut rng = rand::thread_rng();
        let mut products = Vec::with_capacity(count);

        let categories = vec!["Electronics", "Clothing", "Books", "Home", "Sports", "Toys"];
        let tags_pool = vec!["new", "sale", "popular", "featured", "limited", "premium"];

        for _ in 0..count {
            let name_len = rng.gen_range(5..20);
            let name: String = (0..name_len)
                .map(|_| rng.sample(Alphanumeric) as char)
                .collect();

            let desc_len = rng.gen_range(20..100);
            let description: String = (0..desc_len)
                .map(|_| rng.sample(Alphanumeric) as char)
                .collect();

            let price = rng.gen_range(1.0..1000.0);
            let category = categories[rng.gen_range(0..categories.len())].to_string();
            let stock_quantity = rng.gen_range(0..1000);

            let tag_count = rng.gen_range(0..4);
            let tags: Vec<String> = (0..tag_count)
                .map(|_| tags_pool[rng.gen_range(0..tags_pool.len())].to_string())
                .collect();

            let metadata = serde_json::json!({
            "weight": rng.gen_range(0.1..50.0),
            "dimensions": {
            "width": rng.gen_range(1..100),
            "height": rng.gen_range(1..100),
            "depth": rng.gen_range(1..100),
            },
            "rating": rng.gen_range(1.0..5.0),
            })
            .to_string();

            products.push(Product::new(
                name,
                description,
                price,
                category,
                stock_quantity,
                tags,
                metadata,
            ));
        }

        self.load_products(products)
    }
}
