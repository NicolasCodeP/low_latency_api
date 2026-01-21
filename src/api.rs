use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rkyv::ser::Serializer;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::{
    database::Database,
    models::{ApiError, PaginatedResponse, ProductQuery},
};

/// Application state shared across all routes
#[derive(Clone)]
pub struct AppState {
    pub database: Arc<Database>,
}

impl AppState {
    pub fn new(database: Database) -> Self {
        Self {
            database: Arc::new(database),
        }
    }
}

/// Request structure for file operations
#[derive(Debug, Deserialize, Serialize)]
pub struct FileRequest {
    pub path: String,
}

/// Convert ApiError to Axum response
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self {
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::ValidationError(_) => StatusCode::BAD_REQUEST,
            ApiError::SerializationError(_) => StatusCode::BAD_REQUEST,
            ApiError::DeserializationError(_) => StatusCode::BAD_REQUEST,
            ApiError::DatabaseError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::InternalError => StatusCode::INTERNAL_SERVER_ERROR,
        };

        let body = Json(serde_json::json!({
            "error": self.to_string(),
            "status": status.as_u16(),
        }));

        (status, body).into_response()
    }
}

/// Create the main application router
pub fn create_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/products", get(get_products))
        .route("/products/{id}", get(get_product_by_id))
        .route("/health", get(health_check))
        .route("/benchmark/json", get(benchmark_json))
        .route("/benchmark/rkyv", get(benchmark_rkyv))
        .route("/database/import/json", post(import_from_json))
        .route("/database/export/rkyv", post(export_to_rkyv))
        .route("/database/import/rkyv", post(import_from_rkyv))
        .route("/database/export/json", post(export_to_json))
        .with_state(state)
}

/// Root endpoint
async fn root() -> &'static str {
    "Low-latency REST API with zero-copy serialization using rkyv"
}

/// Health check endpoint
async fn health_check() -> Json<serde_json::Value> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    Json(serde_json::json!({
        "status": "healthy",
        "timestamp": timestamp,
    }))
}

/// Get all products with filtering and pagination
async fn get_products(
    State(state): State<AppState>,
    Query(query): Query<ProductQuery>,
) -> Result<Json<PaginatedResponse<serde_json::Value>>, ApiError> {
    let (products, total) = state.database.get_products(&query)?;

    let page = query.page.unwrap_or(1);
    let page_size = query.page_size.unwrap_or(20);
    let total_pages = (total as f64 / page_size as f64).ceil() as u64;

    // Convert products to JSON for response
    let json_products: Vec<serde_json::Value> = products
        .into_iter()
        .map(|p| serde_json::to_value(p).unwrap())
        .collect();

    Ok(Json(PaginatedResponse {
        data: json_products,
        page,
        page_size,
        total,
        total_pages,
    }))
}

/// Get a single product by ID
async fn get_product_by_id(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let product = state
        .database
        .get_product(id)
        .ok_or_else(|| ApiError::NotFound("Product not found".to_string()))?;

    Ok(Json(serde_json::to_value(product)?))
}

/// Benchmark endpoint using JSON serialization
async fn benchmark_json(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use std::time::Instant;

    let start = Instant::now();

    // Get all products
    let query = ProductQuery {
        page: Some(1),
        page_size: Some(1000), // Get more products for benchmarking
        ..Default::default()
    };

    let (products, total) = state.database.get_products(&query)?;

    // Serialize to JSON
    let json_data = serde_json::to_string(&products)
        .map_err(|e| ApiError::SerializationError(e.to_string()))?;

    let duration = start.elapsed();

    Ok(Json(serde_json::json!({
        "benchmark": "json_serialization",
        "product_count": products.len(),
        "total_products": total,
        "json_size_bytes": json_data.len(),
        "duration_ns": duration.as_nanos(),
        "duration_ms": duration.as_millis(),
        "throughput_mb_per_sec": (json_data.len() as f64 / duration.as_secs_f64()) / 1_000_000.0,
    })))
}

/// Benchmark endpoint using rkyv serialization
async fn benchmark_rkyv(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use std::time::Instant;

    let start = Instant::now();

    // Get all products
    let query = ProductQuery {
        page: Some(1),
        page_size: Some(1000), // Get more products for benchmarking
        ..Default::default()
    };

    let (products, total) = state.database.get_products(&query)?;

    // Serialize with rkyv using a simpler approach
    let mut serializer = rkyv::ser::serializers::AllocSerializer::<0>::default();
    // Use serialize_unsized_value instead of serialize_value
    serializer
        .serialize_unsized_value(&products)
        .map_err(|e| ApiError::SerializationError(e.to_string()))?;

    let rkyv_data = serializer.into_serializer().into_inner();

    let duration = start.elapsed();

    // Fix multiplication by casting to f64 first
    let product_size = std::mem::size_of::<crate::models::Product>() as f64;
    let product_count = products.len() as f64;
    let compression_ratio = rkyv_data.len() as f64 / (product_count * product_size);

    Ok(Json(serde_json::json!({
        "benchmark": "rkyv_serialization",
        "product_count": products.len(),
        "total_products": total,
        "rkyv_size_bytes": rkyv_data.len(),
        "duration_ns": duration.as_nanos(),
        "duration_ms": duration.as_millis(),
        "throughput_mb_per_sec": (rkyv_data.len() as f64 / duration.as_secs_f64()) / 1_000_000.0,
        "compression_ratio": compression_ratio,
    })))
}

/// Import products from a JSON file
async fn import_from_json(
    State(state): State<AppState>,
    Json(request): Json<FileRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.database.load_from_json(&request.path)?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "message": "Products imported from JSON file",
        "path": request.path,
        "total_products": state.database.total_products(),
    })))
}

/// Export database to disk using rkyv format
async fn export_to_rkyv(
    State(state): State<AppState>,
    Json(request): Json<FileRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.database.save_to_disk(&request.path)?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "message": "Database exported to rkyv file",
        "path": request.path,
        "total_products": state.database.total_products(),
    })))
}

/// Export database to JSON file
async fn export_to_json(
    State(state): State<AppState>,
    Json(request): Json<FileRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.database.export_to_json(&request.path)?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "message": "Products exported to JSON file",
        "path": request.path,
        "total_products": state.database.total_products(),
    })))
}

/// Import database from rkyv serialized file
async fn import_from_rkyv(
    State(state): State<AppState>,
    Json(request): Json<FileRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.database.load_from_rkyv(&request.path)?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "message": "Database imported from rkyv file",
        "path": request.path,
        "total_products": state.database.total_products(),
    })))
}
