//! Shared synthetic ModernBERT F16 checkpoint generator for in-process judge tests.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use engram_judge_core::f16::f32_to_f16;

const ENC_CFG: &str = r#"{
  "vocab_size": 16,
  "hidden_size": 64,
  "num_hidden_layers": 2,
  "num_attention_heads": 1,
  "intermediate_size": 64,
  "global_attn_every_n_layers": 2,
  "local_attention": 16,
  "layer_norm_eps": 1e-5,
  "cls_token_id": 1,
  "sep_token_id": 2,
  "layer_types": ["full_attention", "sliding_attention"]
}"#;

const TOK_JSON: &str = r#"{
  "version": "1.0",
  "truncation": null,
  "padding": null,
  "added_tokens": [
    {"id": 0, "content": "[UNK]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true},
    {"id": 1, "content": "[CLS]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true},
    {"id": 2, "content": "[SEP]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}
  ],
  "normalizer": {"type": "Lowercase"},
  "pre_tokenizer": {"type": "WhitespaceSplit"},
  "model": {
    "type": "WordLevel",
    "vocab": {"[UNK]": 0, "[CLS]": 1, "[SEP]": 2, "def": 3, "fn": 4, "return": 5, "alpha": 6, "beta": 7, "sum": 8, "value": 9, "total": 10},
    "unk_token": "[UNK]"
  }
}"#;

fn build_synthetic_safetensors() -> Vec<u8> {
    let specs: [(&str, [usize; 2], usize, f32); 14] = [
        ("embeddings.tok_embeddings.weight", [16, 64], 16 * 64, 0.25),
        ("embeddings.norm.weight", [64, 0], 64, 1.0),
        ("layers.0.attn.Wqkv.weight", [192, 64], 192 * 64, 0.08),
        ("layers.0.attn.Wo.weight", [64, 64], 64 * 64, 0.1),
        ("layers.0.mlp_norm.weight", [64, 0], 64, 1.0),
        ("layers.0.mlp.Wi.weight", [128, 64], 128 * 64, 0.06),
        ("layers.0.mlp.Wo.weight", [64, 64], 64 * 64, 0.08),
        ("layers.1.attn_norm.weight", [64, 0], 64, 1.0),
        ("layers.1.attn.Wqkv.weight", [192, 64], 192 * 64, 0.08),
        ("layers.1.attn.Wo.weight", [64, 64], 64 * 64, 0.1),
        ("layers.1.mlp_norm.weight", [64, 0], 64, 1.0),
        ("layers.1.mlp.Wi.weight", [128, 64], 128 * 64, 0.06),
        ("layers.1.mlp.Wo.weight", [64, 64], 64 * 64, 0.08),
        ("final_norm.weight", [64, 0], 64, 1.0),
    ];
    let mut header = serde_json::Map::new();
    let mut data = Vec::new();
    for (i, (name, dims, len, scale)) in specs.iter().enumerate() {
        let start = data.len();
        for j in 0..*len {
            let val = if dims[1] == 0 {
                *scale
            } else {
                (((i * 31 + j * 17) % 19) as f32 - 9.0) * (*scale / 9.0)
            };
            data.extend_from_slice(&f32_to_f16(val).to_le_bytes());
        }
        let shape: Vec<usize> = if dims[1] == 0 {
            vec![dims[0]]
        } else {
            vec![dims[0], dims[1]]
        };
        header.insert(
            (*name).to_string(),
            serde_json::json!({"dtype": "F16", "shape": shape, "data_offsets": [start, data.len()]}),
        );
    }
    let mut hdr_bytes = serde_json::to_vec(&serde_json::Value::Object(header)).unwrap();
    while !hdr_bytes.len().is_multiple_of(8) {
        hdr_bytes.push(b' ');
    }
    let mut out = (hdr_bytes.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(&hdr_bytes);
    out.extend_from_slice(&data);
    out
}

pub fn install_synthetic_models(root: &Path) -> PathBuf {
    let models = root.join("models");
    let weights = build_synthetic_safetensors();
    for lang in ["python", "rust"] {
        let dir = models.join(lang);
        std::fs::create_dir_all(dir.join("encoder")).unwrap();
        std::fs::create_dir_all(dir.join("tokenizer")).unwrap();
        std::fs::write(dir.join("model.safetensors"), &weights).unwrap();
        std::fs::write(dir.join("encoder/config.json"), ENC_CFG).unwrap();
        std::fs::write(dir.join("tokenizer/tokenizer.json"), TOK_JSON).unwrap();
        std::fs::write(
            dir.join("lazy.json"),
            r#"{"checkpoint":"synthetic-2l","weight_prefix":"","pooling":"cls"}"#,
        )
        .unwrap();
    }
    std::fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python","checkpoint":"synthetic-2l","threshold":0.5,"max_len":64},"rust":{"dir":"rust","checkpoint":"synthetic-2l","threshold":0.5,"max_len":64}}}"#,
    )
    .unwrap();
    models
}
