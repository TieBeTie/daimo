use std::collections::HashSet;
use std::path::Path;

use serde_json::Value;

/// The word-level vocabulary of tokenizer.json. The Hugging Face tokenizer has no decoder, so the text is the
/// tokens joined with a space, special tokens dropped.
pub struct Vocab {
    tokens: Vec<String>,
    special: HashSet<i64>,
}

impl Vocab {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let vocab = v["model"]["vocab"].as_object().ok_or("tokenizer.json: model.vocab is missing")?;
        let mut tokens = vec![String::new(); vocab.len()];
        for (token, id) in vocab {
            let id = id.as_u64().ok_or("tokenizer.json: a token id is not a number")? as usize;
            *tokens.get_mut(id).ok_or("tokenizer.json: token ids are not dense")? = token.clone();
        }
        let special = v["added_tokens"]
            .as_array()
            .map(|a| a.iter().filter(|t| t["special"].as_bool() == Some(true)).filter_map(|t| t["id"].as_i64()).collect())
            .unwrap_or_default();
        Ok(Self { tokens, special })
    }

    pub fn decode(&self, ids: &[i64]) -> String {
        let words: Vec<&str> = ids
            .iter()
            .filter(|id| !self.special.contains(id))
            .filter_map(|&id| self.tokens.get(usize::try_from(id).ok()?).map(String::as_str))
            .collect();
        words.join(" ")
    }
}
