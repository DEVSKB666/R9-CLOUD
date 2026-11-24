use crate::{
    auth::User,
    error::{ApiError, ApiResult},
    routes::now,
    AppState,
};
use axum::{body::Bytes, extract::State, http::HeaderMap, Json};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::Row;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Checkout {
    pub kind: String,
    pub item_id: String,
}
pub async fn checkout(
    State(s): State<AppState>,
    User(user): User,
    Json(p): Json<Checkout>,
) -> ApiResult<Json<Value>> {
    if !s.config.billing_enabled {
        return Err(ApiError::config("Payments (disabled for this workspace)"));
    }
    if s.config.stripe_secret_key.is_empty() {
        return Err(ApiError::config("Stripe test checkout"));
    }
    let order = uuid::Uuid::new_v4().to_string();
    let (currency, amount, name, price, credits, items) = if p.kind == "pack" {
        let row = sqlx::query("SELECT * FROM packs WHERE id=$1 AND status='published'")
            .bind(&p.item_id)
            .fetch_optional(&s.db)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let samples = sqlx::query("SELECT id FROM samples WHERE pack_id=$1 AND status='published'")
            .bind(&p.item_id)
            .fetch_all(&s.db)
            .await?;
        if samples.is_empty() {
            return Err(ApiError::bad("This pack has no published sounds"));
        }
        let items = samples
            .iter()
            .map(|r| r.try_get::<String, _>("id"))
            .collect::<Result<Vec<_>, _>>()?;
        (
            row.try_get::<String, _>("currency")?,
            row.try_get::<i64, _>("price_minor")?,
            row.try_get::<String, _>("title")?,
            row.try_get::<String, _>("stripe_price_id")?,
            0,
            items,
        )
    } else if p.kind == "subscription" {
        let row = sqlx::query("SELECT * FROM plans WHERE id=$1 AND active=1")
            .bind(&p.item_id)
            .fetch_optional(&s.db)
            .await?
            .ok_or_else(ApiError::not_found)?;
        if sqlx::query("SELECT user_id FROM subscriptions WHERE user_id=$1 AND status IN ('active','trialing','past_due')").bind(&user.sub).fetch_optional(&s.db).await?.is_some(){return Err(ApiError::conflict("This account already has a membership. Manage the existing subscription before starting another."));}
        (
            row.try_get::<String, _>("currency")?,
            row.try_get::<i64, _>("price_minor")?,
            row.try_get::<String, _>("name")?,
            row.try_get::<String, _>("stripe_price_id")?,
            row.try_get::<i64, _>("credits")?,
            vec![],
        )
    } else {
        return Err(ApiError::bad("Choose pack or subscription checkout"));
    };
    if amount <= 0 {
        return Err(ApiError::bad(
            "Set a positive test price before selling this item",
        ));
    }
    if !price.is_empty() {
        let canonical = stripe_get(&s, &format!("prices/{price}")).await?;
        if canonical["livemode"] != false
            || canonical["currency"] != currency
            || canonical["unit_amount"].as_i64() != Some(amount)
            || (p.kind == "subscription" && canonical["recurring"]["interval"] != "month")
        {
            return Err(ApiError::bad(
                "Stripe test Price settings do not match this catalog item",
            ));
        }
    }
    sqlx::query("INSERT INTO orders(id,user_id,kind,item_id,currency,amount_minor,created_at,items_json) VALUES($1,$2,$3,$4,$5,$6,$7,$8)").bind(&order).bind(&user.sub).bind(&p.kind).bind(&p.item_id).bind(&currency).bind(amount).bind(now()).bind(json!(items).to_string()).execute(&s.db).await?;
    let mode = if p.kind == "pack" {
        "payment"
    } else {
        "subscription"
    };
    let mut form = vec![
        ("mode".to_owned(), mode.to_owned()),
        ("success_url".into(), s.config.checkout_return_url.clone()),
        ("cancel_url".into(), s.config.checkout_return_url.clone()),
        ("client_reference_id".into(), user.sub.clone()),
        ("customer_email".into(), user.email.clone()),
        ("metadata[orderId]".into(), order.clone()),
        ("line_items[0][quantity]".into(), "1".into()),
    ];
    if !price.is_empty() {
        form.push(("line_items[0][price]".into(), price));
    } else {
        form.extend([
            (
                "line_items[0][price_data][currency]".into(),
                currency.clone(),
            ),
            (
                "line_items[0][price_data][unit_amount]".into(),
                amount.to_string(),
            ),
            ("line_items[0][price_data][product_data][name]".into(), name),
        ]);
    }
    if p.kind == "subscription" {
        form.extend([
            (
                "subscription_data[metadata][userId]".into(),
                user.sub.clone(),
            ),
            (
                "subscription_data[metadata][planId]".into(),
                p.item_id.clone(),
            ),
            (
                "subscription_data[metadata][creditsPerPeriod]".into(),
                credits.to_string(),
            ),
        ]);
    } else {
        form.push((
            "payment_intent_data[metadata][orderId]".into(),
            order.clone(),
        ));
    }
    let response = s
        .http
        .post("https://api.stripe.com/v1/checkout/sessions")
        .bearer_auth(&s.config.stripe_secret_key)
        .header("Idempotency-Key", &order)
        .form(&form)
        .send()
        .await
        .map_err(|_| ApiError::config("Stripe connectivity"))?;
    let status = response.status();
    let session: Value = response
        .json()
        .await
        .map_err(|_| ApiError::config("Stripe response"))?;
    if !status.is_success() {
        sqlx::query("UPDATE orders SET status='failed' WHERE id=$1")
            .bind(&order)
            .execute(&s.db)
            .await?;
        return Err(ApiError::bad(
            session["error"]["message"]
                .as_str()
                .unwrap_or("Stripe could not create this checkout"),
        ));
    }
    if session["livemode"] != false {
        return Err(ApiError::bad("Live checkout is disabled"));
    }
    let session_id = session["id"]
        .as_str()
        .ok_or_else(|| ApiError::config("Stripe session"))?;
    let url = session["url"]
        .as_str()
        .ok_or_else(|| ApiError::config("Stripe checkout URL"))?;
    let parsed = url::Url::parse(url).map_err(|_| ApiError::config("Stripe checkout URL"))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("checkout.stripe.com") {
        return Err(ApiError::config("Stripe checkout URL"));
    }
    sqlx::query("UPDATE orders SET checkout_session=$1 WHERE id=$2")
        .bind(session_id)
        .bind(&order)
        .execute(&s.db)
        .await?;
    Ok(Json(json!({"url":url,"orderId":order,"mode":"test"})))
}
pub fn verify_signature(secret: &str, header: &str, body: &[u8], timestamp: i64) -> bool {
    if secret.is_empty() || header.len() > 4096 {
        return false;
    }
    let times: Vec<_> = header
        .split(',')
        .filter_map(|s| s.strip_prefix("t="))
        .collect();
    if times.len() != 1 {
        return false;
    }
    let Ok(t) = times[0].parse::<i64>() else {
        return false;
    };
    if timestamp.abs_diff(t) > 300 {
        return false;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC key");
    mac.update(times[0].as_bytes());
    mac.update(b".");
    mac.update(body);
    header
        .split(',')
        .filter_map(|s| s.strip_prefix("v1="))
        .any(|sig| hex::decode(sig).is_ok_and(|sig| mac.clone().verify_slice(&sig).is_ok()))
}
pub async fn webhook(
    State(s): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    if !s.config.billing_enabled {
        return Err(ApiError::config("Payments (disabled for this workspace)"));
    }
    if s.config.stripe_webhook_secret.is_empty() {
        return Err(ApiError::config("Stripe webhook signing secret"));
    }
    let signature = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_signature(
        &s.config.stripe_webhook_secret,
        signature,
        &body,
        chrono::Utc::now().timestamp(),
    ) {
        return Err(ApiError::bad("Webhook signature is invalid or expired"));
    }
    let event: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad("Invalid webhook JSON"))?;
    process_event(&s, &event).await?;
    Ok(Json(json!({"received":true})))
}
async fn stripe_get(s: &AppState, path: &str) -> ApiResult<Value> {
    if s.config.stripe_secret_key.is_empty() {
        return Err(ApiError::config("Stripe"));
    }
    if path.contains("..")
        || path.contains('?')
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
    {
        return Err(ApiError::bad("Invalid Stripe resource"));
    }
    let response = s
        .http
        .get(format!("https://api.stripe.com/v1/{path}"))
        .bearer_auth(&s.config.stripe_secret_key)
        .send()
        .await
        .map_err(|_| ApiError::config("Stripe connectivity"))?;
    if !response.status().is_success() {
        return Err(ApiError::config("Stripe resource verification"));
    }
    response
        .json()
        .await
        .map_err(|_| ApiError::config("Stripe response"))
}
fn object_id(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("id").and_then(Value::as_str))
}
pub async fn process_event(s: &AppState, event: &Value) -> ApiResult<()> {
    let event_id = event["id"]
        .as_str()
        .filter(|v| v.starts_with("evt_") && v.len() < 200)
        .ok_or_else(|| ApiError::bad("Invalid event ID"))?;
    let kind = event["type"]
        .as_str()
        .ok_or_else(|| ApiError::bad("Invalid event type"))?;
    if event["livemode"] != false {
        return Err(ApiError::bad("Only test-mode events are accepted"));
    }
    let object = &event["data"]["object"];
    // Fetch subscription metadata before the transaction; invoice delivery may precede checkout completion.
    let mut grant: Option<(String, String, String, i64)> = None;
    if kind == "invoice.paid"
        && matches!(
            object["billing_reason"].as_str(),
            Some("subscription_create" | "subscription_cycle")
        )
    {
        let subscription = object_id(&object["subscription"])
            .or_else(|| object_id(&object["parent"]["subscription_details"]["subscription"]));
        if let Some(subscription) = subscription {
            if let Some(row) = sqlx::query(
                "SELECT user_id,plan_id,credits_per_period FROM subscriptions WHERE stripe_id=$1",
            )
            .bind(subscription)
            .fetch_optional(&s.db)
            .await?
            {
                grant = Some((
                    row.try_get("user_id")?,
                    row.try_get("plan_id")?,
                    subscription.into(),
                    row.try_get("credits_per_period")?,
                ));
            } else {
                let sub = stripe_get(s, &format!("subscriptions/{subscription}")).await?;
                let user = sub["metadata"]["userId"]
                    .as_str()
                    .ok_or_else(|| ApiError::bad("Subscription account metadata is missing"))?
                    .to_owned();
                let plan = sub["metadata"]["planId"]
                    .as_str()
                    .ok_or_else(|| ApiError::bad("Subscription plan metadata is missing"))?
                    .to_owned();
                let credits = sub["metadata"]["creditsPerPeriod"]
                    .as_str()
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|n| (1..=100000).contains(n))
                    .ok_or_else(|| ApiError::bad("Invalid subscription credit allowance"))?;
                let price: String = sqlx::query("SELECT stripe_price_id FROM plans WHERE id=$1")
                    .bind(&plan)
                    .fetch_optional(&s.db)
                    .await?
                    .ok_or_else(|| ApiError::bad("Subscription plan not found"))?
                    .try_get("stripe_price_id")?;
                if sub["livemode"] != false || sub["items"]["data"][0]["price"]["id"] != price {
                    return Err(ApiError::bad("Subscription does not match this store"));
                }
                grant = Some((user, plan, subscription.into(), credits));
            }
        }
    }
    let mut tx = s.db.begin().await?;
    let inserted =
        sqlx::query("INSERT INTO webhook_events VALUES($1,$2,$3) ON CONFLICT(event_id) DO NOTHING")
            .bind(event_id)
            .bind(kind)
            .bind(now())
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if inserted == 0 {
        tx.rollback().await?;
        return Ok(());
    }
    if matches!(
        kind,
        "checkout.session.completed" | "checkout.session.async_payment_succeeded"
    ) && object["payment_status"] == "paid"
    {
        if let Some(order_id) = object["metadata"]["orderId"].as_str() {
            if let Some(order) = sqlx::query("SELECT * FROM orders WHERE id=$1")
                .bind(order_id)
                .fetch_optional(&mut *tx)
                .await?
            {
                let expected_session: Option<String> = order.try_get("checkout_session")?;
                let amount: i64 = order.try_get("amount_minor")?;
                let currency: String = order.try_get("currency")?;
                if expected_session.as_deref() != object["id"].as_str()
                    || object["amount_total"].as_i64() != Some(amount)
                    || object["currency"] != currency
                {
                    return Err(ApiError::bad(
                        "Paid checkout does not match its server order",
                    ));
                }
                let user: String = order.try_get("user_id")?;
                let order_kind: String = order.try_get("kind")?;
                if order_kind == "pack" {
                    let items: Vec<String> =
                        serde_json::from_str(&order.try_get::<String, _>("items_json")?)
                            .map_err(|_| ApiError::bad("Invalid order snapshot"))?;
                    for sample in items {
                        sqlx::query("INSERT INTO licenses VALUES($1,$2,$3,'pack',$4,$5) ON CONFLICT(user_id,sample_id) DO NOTHING").bind(uuid::Uuid::new_v4().to_string()).bind(&user).bind(sample).bind(order_id).bind(now()).execute(&mut *tx).await?;
                    }
                } else if order_kind == "subscription" {
                    if let Some(subscription) = object_id(&object["subscription"]) {
                        let plan: String = order.try_get("item_id")?;
                        let credits: i64 = sqlx::query("SELECT credits FROM plans WHERE id=$1")
                            .bind(&plan)
                            .fetch_one(&mut *tx)
                            .await?
                            .try_get("credits")?;
                        sqlx::query("INSERT INTO subscriptions VALUES($1,$2,$3,'active',$4) ON CONFLICT(user_id) DO UPDATE SET stripe_id=excluded.stripe_id,plan_id=excluded.plan_id,status='active',credits_per_period=excluded.credits_per_period").bind(&user).bind(subscription).bind(plan).bind(credits).execute(&mut *tx).await?;
                    }
                }
                sqlx::query("UPDATE orders SET status='paid' WHERE id=$1")
                    .bind(order_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    if let Some((user, plan, subscription, credits)) = grant {
        let invoice = object["id"]
            .as_str()
            .ok_or_else(|| ApiError::bad("Invoice ID is missing"))?;
        let key = format!("invoice:{invoice}");
        let exists = sqlx::query("SELECT id FROM credits_ledger WHERE idempotency_key=$1")
            .bind(&key)
            .fetch_optional(&mut *tx)
            .await?
            .is_some();
        if !exists {
            if sqlx::query("SELECT id FROM users WHERE id=$1")
                .bind(&user)
                .fetch_optional(&mut *tx)
                .await?
                .is_none()
            {
                return Err(ApiError::bad("Subscription account not found"));
            }
            sqlx::query("INSERT INTO wallets VALUES($1,0) ON CONFLICT(user_id) DO NOTHING")
                .bind(&user)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE wallets SET balance=balance+$2 WHERE user_id=$1")
                .bind(&user)
                .bind(credits)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO credits_ledger VALUES($1,$2,$3,'Monthly membership credits',$4,NULL,$5)").bind(uuid::Uuid::new_v4().to_string()).bind(&user).bind(credits).bind(key).bind(now()).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO subscriptions VALUES($1,$2,$3,'active',$4) ON CONFLICT(user_id) DO UPDATE SET stripe_id=excluded.stripe_id,status='active'").bind(user).bind(subscription).bind(plan).bind(credits).execute(&mut *tx).await?;
    }
    if kind == "customer.subscription.deleted" || kind == "invoice.payment_failed" {
        let subscription = if kind == "customer.subscription.deleted" {
            object["id"].as_str()
        } else {
            object_id(&object["subscription"])
                .or_else(|| object_id(&object["parent"]["subscription_details"]["subscription"]))
        };
        if let Some(subscription) = subscription {
            sqlx::query("UPDATE subscriptions SET status=$1 WHERE stripe_id=$2")
                .bind(if kind == "customer.subscription.deleted" {
                    "cancelled"
                } else {
                    "past_due"
                })
                .bind(subscription)
                .execute(&mut *tx)
                .await?;
        }
    }
    if kind == "charge.refunded" || kind == "charge.dispute.created" {
        // Refunds require Owner review; never silently delete downloaded audio or mutate historical ledger rows.
        sqlx::query("INSERT INTO audit_log VALUES($1,'stripe',$2,$3,'null',$4,$5,$6)")
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(kind)
            .bind(object["id"].as_str().unwrap_or(event_id))
            .bind(json!({"eventId":event_id}).to_string())
            .bind("Payment refund or dispute requires Owner review")
            .bind(now())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
