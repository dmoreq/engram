use super::*;

#[test]
fn accepts_ordinary_words() {
    for text in [
        "task-1 pending",
        "risk-averse reviewer",
        "desk-lamp on the shelf",
        "sk-learn pipeline",
        "application.configuration.properties",
        "https://deploy@example.com:8443",
    ] {
        assert_eq!(suspected_secret(text), None, "{text}");
    }
}

#[test]
fn accepts_short_prefixes() {
    for text in ["sk-12345", "ghp_abcdef", "eyJhbGciOi"] {
        assert_eq!(suspected_secret(text), None, "{text}");
    }
}

#[test]
fn rejects_each_pattern() {
    let openai = format!("sk-{}", "a".repeat(24));
    let github = format!("ghp_{}", "a".repeat(36));
    let github_pat = format!("github_pat_{}", "a".repeat(22));
    let aws = format!("AKIA{}", "A".repeat(16));
    let jwt = format!(
        "eyJ{}.eyJ{}.{}",
        "a".repeat(10),
        "b".repeat(10),
        "c".repeat(10)
    );
    let pem = format!("-----BEGIN {} PRIVATE KEY-----", "RSA");
    let slack = format!("xoxb-{}", "1".repeat(12));
    let bearer = format!("Bearer a1B2{}", "c".repeat(20));
    let database = "postgres://user:pass@localhost/db";

    for (text, label) in [
        (openai, "openai-key"),
        (github, "github-token"),
        (github_pat, "github-token"),
        (aws, "aws-access-key"),
        (jwt, "jwt"),
        (pem, "private-key"),
        (slack, "slack-token"),
        (bearer, "bearer-token"),
        (database.to_string(), "database-url"),
    ] {
        assert_eq!(suspected_secret(&text), Some(label), "{text}");
    }
}

#[test]
fn jwt_detected_in_json_string_and_env_assignment() {
    let seg1 = format!("eyJ{}", "a".repeat(10));
    let seg2 = format!("eyJ{}", "b".repeat(10));
    let seg3 = "c".repeat(10);
    let bare = format!("{seg1}.{seg2}.{seg3}");
    // JSON string value and KEY=assignment shapes: the JWT never starts a
    // whitespace-delimited word, yet must still be detected.
    for text in [
        format!(r#"{{"token": "{bare}"}}"#),
        format!("JWT={bare}"),
        format!("auth = Bearer {bare};"),
    ] {
        assert_eq!(suspected_secret(&text), Some("jwt"), "{text}");
    }
}

#[test]
fn jwt_with_trailing_sentence_period_still_detected() {
    let seg1 = format!("eyJ{}", "a".repeat(10));
    let seg2 = format!("eyJ{}", "b".repeat(10));
    let seg3 = "c".repeat(10);
    // A sentence-final dot used to shrink the last segment to an empty
    // part and bypass the shape check.
    assert_eq!(
        suspected_secret(&format!("token leaked {seg1}.{seg2}.{seg3}.")),
        Some("jwt")
    );
}

#[test]
fn database_url_detects_redis_mariadb_and_password_only() {
    assert_eq!(
        suspected_secret("redis://:s3cret@host:6379/0"),
        Some("database-url")
    );
    assert_eq!(
        suspected_secret("rediss://:s3cret@host:6379/0"),
        Some("database-url")
    );
    assert_eq!(
        suspected_secret("mariadb://root:s3cret@host/db"),
        Some("database-url")
    );
    assert_eq!(
        suspected_secret("postgresql://:s3cret@host/db"),
        Some("database-url")
    );
    // Negative shapes: empty password and credential-less URLs stay clean.
    assert_eq!(suspected_secret("redis://host:6379/0"), None);
    assert_eq!(suspected_secret("mariadb://root@host/db"), None);
    assert_eq!(suspected_secret("redis://user:@host/0"), None);
}

#[test]
fn jwt_negative_shapes_stay_undetected() {
    let seg = format!("eyJ{}", "a".repeat(10));
    let full = format!("{seg}.{seg}.{seg}");
    // eyJ prefix alone, two-segment and short-segment shapes, and a
    // mid-word false hit all stay undetected.
    for text in [
        "eyJhbGciOi".to_string(),
        format!("{seg}.{seg}"),
        format!("{}.{}.{}", "a".repeat(10), "b".repeat(10), "c".repeat(10)),
        format!("word{full}"),
    ] {
        assert_eq!(suspected_secret(&text), None, "{text}");
    }
}

#[test]
fn boundary_rules() {
    let embedded = format!("task-{}", "a".repeat(24));
    assert_eq!(suspected_secret(&embedded), None);
    let at_boundary = format!("-- sk-{}", "a".repeat(24));
    assert_eq!(suspected_secret(&at_boundary), Some("openai-key"));
}

#[test]
fn database_url_requires_a_password() {
    assert_eq!(suspected_secret("postgres://user:@host/db"), None);
    assert_eq!(
        suspected_secret("mysql://user:pass@host/db"),
        Some("database-url")
    );
}

#[test]
fn bearer_is_case_insensitive() {
    let text = format!("bearer a1B2{}", "c".repeat(20));
    assert_eq!(suspected_secret(&text), Some("bearer-token"));
}

#[test]
fn snake_kebab_prose_and_extra_db_schemes() {
    // Snake/kebab prose without digit/uppercase entropy must not trigger.
    assert_eq!(suspected_secret("sk-learn_pipeline_configuration"), None);
    assert_eq!(suspected_secret("sk-my-kebab-prose-identifier"), None);
    assert_eq!(suspected_secret("bearer token_with_snake_case_words"), None);
    assert_eq!(
        suspected_secret("Bearer some-kebab-prose-string-here"),
        None
    );

    // Extra schemes + whitespace-terminated authority.
    assert_eq!(
        suspected_secret("mongodb+srv://app:s3cret@cluster.example/db"),
        Some("database-url")
    );
    assert_eq!(
        suspected_secret("amqps://svc:s3cret@mq.example"),
        Some("database-url")
    );
    assert_eq!(
        suspected_secret("postgres://host/db then user:pass@later"),
        None
    );
}

#[test]
fn provider_tokens_and_env_var_names_behave_accurately() {
    for (p, tail, label) in [
        ("KGAT_", "a".repeat(24), "kaggle-token"),
        ("hf_", "a".repeat(24), "huggingface-token"),
        ("glpat-", "a".repeat(20), "gitlab-token"),
        ("AIza", "a".repeat(35), "google-api-key"),
        ("sk_live_", "a".repeat(24), "stripe-key"),
        ("npm_", "a".repeat(30), "npm-token"),
        ("pypi-", "a".repeat(30), "pypi-token"),
    ] {
        assert_eq!(suspected_secret(&format!("{p}{tail}")), Some(label));
    }
    for safe in [
        "source ~/.zshrc.secrets for KAGGLE_API_TOKEN",
        "GEMINI_API_KEY and STRIPE_SECRET_KEY live in 1password",
        "KGAT_short",
        "hf_hub",
    ] {
        assert_eq!(suspected_secret(safe), None, "{safe}");
    }
}
