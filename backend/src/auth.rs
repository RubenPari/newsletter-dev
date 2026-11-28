use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

const COOKIE_NAME: &str = "nd_session";
const SESSION_MAX_AGE_SECS: i64 = 90 * 24 * 60 * 60; // 7,776,000 seconds (90 days)

#[derive(Clone)]
pub struct AuthConfig {
    pub app_password: String,
    pub session_secret: String,
    pub secure_cookie: bool,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub passcode: String,
}

#[derive(Serialize)]
pub struct SessionResponse {
    pub authenticated: bool,
}

impl AuthConfig {
    pub fn verify_passcode(&self, candidate: &str) -> bool {
        let expected_hash = Sha256::digest(self.app_password.as_bytes());
        let candidate_hash = Sha256::digest(candidate.as_bytes());
        bool::from(expected_hash.ct_eq(&candidate_hash))
    }

    pub fn issue_cookie_header(&self) -> String {
        let expires = Utc::now().timestamp() + SESSION_MAX_AGE_SECS;
        let sig = self.sign_timestamp(expires);
        let secure_flag = if self.secure_cookie { "; Secure" } else { "" };
        format!(
            "{COOKIE_NAME}={expires}.{sig}; Path=/; Max-Age={SESSION_MAX_AGE_SECS}; HttpOnly; SameSite=Lax{secure_flag}"
        )
    }

    pub fn is_authenticated(&self, headers: &HeaderMap) -> bool {
        let Some(token) = extract_cookie(headers, COOKIE_NAME) else {
            return false;
        };
        let Some((expires_str, sig_hex)) = token.split_once('.') else {
            return false;
        };
        let Ok(expires) = expires_str.parse::<i64>() else {
            return false;
        };
        if expires <= Utc::now().timestamp() {
            return false;
        }
        let Ok(candidate_bytes) = hex::decode(sig_hex) else {
            return false;
        };
        let expected_bytes = self.sign_bytes(expires);
        if candidate_bytes.len() != expected_bytes.len() {
            return false;
        }
        bool::from(candidate_bytes.ct_eq(&expected_bytes))
    }

    fn sign_bytes(&self, expires: i64) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(self.session_secret.as_bytes())
            .expect("HMAC accepts keys of any length");
        mac.update(format!("v1:{expires}").as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    fn sign_timestamp(&self, expires: i64) -> String {
        hex::encode(self.sign_bytes(expires))
    }
}

fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .find_map(|part| {
            let (k, v) = part.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

pub async fn require_session(
    State(auth): State<AuthConfig>,
    req: Request,
    next: Next,
) -> Response {
    if !auth.is_authenticated(req.headers()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "Accesso richiesto. Inserisci il passcode per continuare."
            })),
        )
            .into_response();
    }
    next.run(req).await
}

pub async fn get_session(
    State(auth): State<AuthConfig>,
    headers: HeaderMap,
) -> Json<SessionResponse> {
    Json(SessionResponse {
        authenticated: auth.is_authenticated(&headers),
    })
}

pub async fn login(
    State(auth): State<AuthConfig>,
    Json(payload): Json<LoginRequest>,
) -> Response {
    if !auth.verify_passcode(&payload.passcode) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Passcode non valido." })),
        )
            .into_response();
    }

    let cookie = HeaderValue::from_str(&auth.issue_cookie_header())
        .expect("valid Set-Cookie header value");
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(SessionResponse {
            authenticated: true,
        }),
    )
        .into_response()
}
