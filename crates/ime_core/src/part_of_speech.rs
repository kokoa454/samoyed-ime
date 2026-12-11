#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
/// 品詞
pub(crate) enum PartOfSpeech {
    Other = 0,          // 「その他」
    Particle = 1,       // 「助詞」
    Auxiliary = 2,      // 「助動詞」
    Prefix = 3,         // 「接頭詞」
    Suffix = 4,         // 「接尾詞」
    NonIndependent = 5, // 「非自立」
    Symbol = 6,         // 「記号」
}
