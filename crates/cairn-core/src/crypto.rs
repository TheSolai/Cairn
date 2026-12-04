//! Recovery phrase and key derivation.
//!
//! The Vault key is derived from a 24-word recovery phrase with Argon2id. The phrase
//! is shown once and never written to disk — only the salt and the KDF parameters are
//! stored, so a stolen Vault file is worthless without it.

use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use sha2::{Digest, Sha256};

/// 256 words, each carrying one byte of entropy. 24 words therefore carry 192 bits.
const WORDLIST: [&str; 256] = [
    "acorn", "agave", "alder", "almond", "aloe", "amaranth", "amber", "anchor", "anise", "apricot", "arbutus", "arrow", "ash", "aspen", "autumn", "avocado",
    "bamboo", "banyan", "basalt", "bay", "beacon", "beech", "bilberry", "birch", "blossom", "bobcat", "bough", "boysenberry", "bramble", "briar", "bridge", "bronze",
    "buckwheat", "calendula", "candle", "canyon", "carbon", "carob", "cascara", "cassia", "cedar", "cellar", "chestnut", "chicory", "cinnamon", "cistus", "citron", "citrus",
    "cleft", "clover", "coconut", "coffee", "comfrey", "compass", "conifer", "copper", "coppice", "coral", "cordia", "coriander", "cork", "cormorant", "cotton", "cowslip",
    "cranberry", "crater", "cypress", "damson", "dandelion", "datil", "dawn", "delta", "desert", "diamond", "dogwood", "drift", "ebony", "elder", "elderflower", "elm",
    "ember", "eucalyptus", "falcon", "fallow", "feather", "fennel", "fig", "figwort", "fir", "firefly", "flame", "flint", "forest", "fossil", "fountain", "foxglove",
    "garnet", "ginkgo", "glacier", "glow", "gorse", "granite", "gravel", "grove", "hackberry", "harbour", "hawthorn", "hazel", "heather", "hemlock", "hollow", "horse",
    "hyssop", "indigo", "iris", "island", "isle", "ivory", "jacaranda", "jasmine", "jasper", "jujube", "jungle", "juniper", "kelp", "kettle", "knoll", "kohlrati",
    "lantern", "larch", "ledge", "lemon", "lemongrass", "lichen", "lilac", "lime", "linden", "linen", "loquat", "lucuma", "magnet", "magnolia", "mandarin", "mango",
    "maple", "marble", "marsh", "meadow", "meteor", "mineral", "mosaic", "mound", "mountain", "mulberry", "myrtle", "nasturtium", "nectar", "nectarine", "nettle", "nook",
    "north", "oasis", "obsidian", "oleander", "olive", "onyx", "opal", "orange", "orbit", "orchard", "oregano", "otter", "pansy", "papaya", "pawpaw", "pear",
    "pebble", "peony", "pepper", "petunia", "pimpernel", "pine", "plantain", "plateau", "plinth", "plum", "pollen", "poppy", "primrose", "purslane", "quarry", "quartz",
    "quince", "radish", "raven", "redwood", "reef", "rhubarb", "ridge", "river", "rosemary", "saffron", "sage", "sandal", "sapphire", "sassafras", "scarlet", "shell",
    "shore", "silver", "slate", "slope", "snapdragon", "sorrel", "spinach", "spruce", "stone", "summit", "sunflower", "sunset", "tamarind", "tansy", "tarragon", "temple",
    "thick", "thicket", "thrift", "thunder", "timber", "tomatillo", "topaz", "tulip", "tundra", "turnip", "umber", "upland", "vale", "valley", "vanilla", "velvet",
    "verbena", "viburnum", "violet", "walnut", "warp", "watercress", "wattle", "wheat", "willow", "winter", "yarrow", "yew", "yucca", "zenith", "zinnia", "zucchini",
];

/// Number of words in a recovery phrase.
pub const PHRASE_WORDS: usize = 24;

/// Argon2id parameters. Deliberately expensive: 64 MiB, three passes.
pub const ARGON2_M_COST_KIB: u32 = 64 * 1024;
pub const ARGON2_T_COST: u32 = 3;
pub const ARGON2_P_COST: u32 = 1;
pub const KEY_LEN: usize = 32;

/// The stored KDF parameters and salt. Never the key itself.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct KeyMaterial {
    pub salt: String,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("word {0} is not in the recovery wordlist")]
    UnknownWord(usize),
    #[error("recovery phrase must have exactly {0} words")]
    WrongLength(usize),
    #[error("key derivation failed: {0}")]
    Derivation(String),
    #[error("wrong recovery phrase")]
    WrongPhrase,
}

/// A recovery phrase held only in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryPhrase {
    words: Vec<String>,
}

impl RecoveryPhrase {
    /// Generates a fresh phrase from the system CSPRNG.
    pub fn generate() -> Self {
        let mut rng = rand::rng();
        let mut bytes = [0u8; PHRASE_WORDS];
        rng.fill_bytes(&mut bytes);
        Self::from_bytes(&bytes)
    }

    /// Builds a phrase from raw entropy bytes (one byte per word).
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let words = bytes
            .iter()
            .take(PHRASE_WORDS)
            .map(|b| WORDLIST[(*b as usize) % WORDLIST.len()].to_string())
            .collect();
        Self { words }
    }

    /// Parses a user-typed phrase. Words are matched case-insensitively.
    pub fn parse(input: &str) -> Result<Self, CryptoError> {
        let parts: Vec<String> = input
            .split_whitespace()
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        if parts.len() != PHRASE_WORDS {
            return Err(CryptoError::WrongLength(parts.len()));
        }
        for (i, w) in parts.iter().enumerate() {
            if !WORDLIST.contains(&w.as_str()) {
                return Err(CryptoError::UnknownWord(i));
            }
        }
        Ok(Self { words: parts })
    }

    /// The phrase as words, for display.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// The phrase as a single space-separated string.
    pub fn to_phrase_string(&self) -> String {
        self.words.join(" ")
    }

    /// Derives the Vault key using the stored salt.
    pub fn derive_key(&self, material: &KeyMaterial) -> Result<[u8; KEY_LEN], CryptoError> {
        let salt = hex::decode(&material.salt)
            .map_err(|e| CryptoError::Derivation(format!("bad salt: {e}")))?;
        let params = Params::new(material.m_cost_kib, material.t_cost, material.p_cost, Some(KEY_LEN))
            .map_err(|e| CryptoError::Derivation(e.to_string()))?;
        let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut key = [0u8; KEY_LEN];
        argon
            .hash_password_into(self.to_phrase_string().as_bytes(), &salt, &mut key)
            .map_err(|e| CryptoError::Derivation(e.to_string()))?;
        Ok(key)
    }
}

/// Fresh key material with a random salt.
pub fn new_key_material() -> KeyMaterial {
    let mut salt = [0u8; 16];
    rand::rng().fill_bytes(&mut salt);
    KeyMaterial {
        salt: hex::encode(salt),
        m_cost_kib: ARGON2_M_COST_KIB,
        t_cost: ARGON2_T_COST,
        p_cost: ARGON2_P_COST,
    }
}

/// SHA-256 of a string, hex encoded. Used for artifact de-duplication.
pub fn sha256_hex(data: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data.as_bytes());
    hex::encode(hasher.finalize())
}

/// SHA-256 of bytes, hex encoded.
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// Random hex token, used for MCP bearer tokens.
pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordlist_has_no_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for w in WORDLIST {
            assert!(seen.insert(w), "duplicate word: {w}");
        }
        assert_eq!(WORDLIST.len(), 256);
    }

    #[test]
    fn generated_phrase_round_trips() {
        let phrase = RecoveryPhrase::generate();
        let s = phrase.to_phrase_string();
        let parsed = RecoveryPhrase::parse(&s).unwrap();
        assert_eq!(phrase, parsed);
    }

    #[test]
    fn phrase_is_case_insensitive() {
        let phrase = RecoveryPhrase::generate();
        let upper = phrase.to_phrase_string().to_uppercase();
        assert_eq!(RecoveryPhrase::parse(&upper).unwrap(), phrase);
    }

    #[test]
    fn wrong_length_is_rejected() {
        assert!(matches!(
            RecoveryPhrase::parse("one two three"),
            Err(CryptoError::WrongLength(3))
        ));
    }

    #[test]
    fn unknown_word_is_rejected() {
        let phrase = RecoveryPhrase::generate();
        let s = phrase.to_phrase_string();
        let bad = s.replacen(phrase.words()[0].as_str(), "zzzzzz", 1);
        assert!(RecoveryPhrase::parse(&bad).is_err());
    }

    #[test]
    fn key_derivation_is_deterministic_and_salt_sensitive() {
        let phrase = RecoveryPhrase::generate();
        let material = new_key_material();
        let k1 = phrase.derive_key(&material).unwrap();
        let k2 = phrase.derive_key(&material).unwrap();
        assert_eq!(k1, k2);

        let other = new_key_material();
        let k3 = phrase.derive_key(&other).unwrap();
        assert_ne!(k1, k3);
    }

    #[test]
    fn different_phrases_give_different_keys() {
        let m = new_key_material();
        let a = RecoveryPhrase::generate();
        let b = RecoveryPhrase::generate();
        assert_ne!(a.derive_key(&m).unwrap(), b.derive_key(&m).unwrap());
    }
}
