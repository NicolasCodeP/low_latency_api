use rkyv::{Archive, Deserialize, Serialize};
use serde::{Deserialize as SerdeDeserialize, Serialize as SerdeSerialize};

/// Product data model with rkyv serialization for zero-copy deserialization
#[derive(
    Archive, Deserialize, Serialize, Debug, Clone, SerdeSerialize, SerdeDeserialize, PartialEq,
)]
pub struct Product {
    pub id: String, // Use String instead of Uuid for rkyv compatibility
    pub name: String,
    pub description: String,
    pub price: f64,
    pub category: String,
    pub in_stock: bool,
    pub stock_quantity: u32,
    pub created_at: String, // Use String instead of DateTime for rkyv compatibility
    pub updated_at: String,
    pub tags: Vec<String>,
    pub metadata: String, // Use String instead of serde_json::Value for rkyv compatibility
}

impl Product {
    /// Create a new product with default values
    pub fn new(
        name: String,
        description: String,
        price: f64,
        category: String,
        stock_quantity: u32,
        tags: Vec<String>,
        metadata: String,
    ) -> Self {
        // Generate a simple ID using timestamp
        use std::time::{SystemTime, UNIX_EPOCH};
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();

        // Simple random number using thread_rng
        use rand::Rng;
        let random_num: u64 = rand::thread_rng().gen_range(0..u64::MAX);

        let id = format!("prod_{}_{}", timestamp, random_num);

        // Use current timestamp as string for created_at and updated_at
        let timestamp_str = timestamp.to_string();

        Self {
            id,
            name,
            description,
            price,
            category,
            in_stock: stock_quantity > 0,
            stock_quantity,
            created_at: timestamp_str.clone(),
            updated_at: timestamp_str,
            tags,
            metadata,
        }
    }
}

/// Query parameters for filtering products
#[derive(Debug, SerdeDeserialize)]
pub struct ProductQuery {
    pub category: Option<String>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub in_stock: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub search: Option<String>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

impl Default for ProductQuery {
    fn default() -> Self {
        Self {
            category: None,
            min_price: None,
            max_price: None,
            in_stock: None,
            tags: None,
            search: None,
            page: Some(1),
            page_size: Some(20),
        }
    }
}

/// Paginated response structure
#[derive(Debug, SerdeSerialize)]
pub struct PaginatedResponse<T> {
    pub data: Vec<T>,
    pub page: u32,
    pub page_size: u32,
    pub total: u64,
    pub total_pages: u64,
}

/// Error types for the API
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Database error: {0}")]
    DatabaseError(String),

    #[error("Serialization error: {0}")]
    SerializationError(String),

    #[error("Deserialization error: {0}")]
    DeserializationError(String),

    #[error("Validation error: {0}")]
    ValidationError(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Internal server error")]
    InternalError,
}

// Implement From traits for error conversions
impl From<rkyv::validation::validators::DefaultValidatorError> for ApiError {
    fn from(err: rkyv::validation::validators::DefaultValidatorError) -> Self {
        ApiError::ValidationError(format!("Rkyv validation error: {:?}", err))
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        ApiError::SerializationError(format!("JSON serialization error: {}", err))
    }
}
