use crate::KanaLayout;

/// 直接かな入力を管理する構造体
/// Google日本語入力 (Mozc kKanaJpMap / kKanaUsMap) の考え方に準拠
#[derive(Clone, PartialEq, Eq)]
pub struct KanaInput {
    pending: String, // 確定していない入力（ Shift+キーで濁音・半濁音などを扱う場合用）
    buffer: String,  // かな入力で組み立て中の未確定かな文字列
    last_was_composition: bool, // 直前の入力が濁点/半濁点の合成で末尾文字を置き換えたか
}

impl KanaInput {
    /// コンストラクタ
    pub fn new() -> Self {
        Self {
            pending: String::new(),
            buffer: String::new(),
            last_was_composition: false,
        }
    }

    /// スキャンコード入力をかな文字に変換し、内部バッファへ反映する。
    ///
    /// 引数:
    /// * `scan`: キーのスキャンコード
    /// * `shift`: Shiftキーが押されているかどうか
    /// * `layout`: キーボード配列
    ///
    /// 戻り値:
    /// * `Option<String>`: 今回の入力で反映されたかな文字列。対応するキーでない場合はNone
    pub fn input(&mut self, scan: u16, shift: bool, layout: KanaLayout) -> Option<String> {
        self.last_was_composition = false;

        let kana = match layout {
            KanaLayout::Jis => self.scan_to_kana_jis(scan, shift),
            KanaLayout::Us => self.scan_to_kana_us(scan, shift),
        }?;

        match kana {
            "゛" => {
                self.pending.clear();
                let result = self.apply_dakuten();
                Some(result.to_string())
            }
            "゜" => {
                self.pending.clear();
                let result = self.apply_handakuten();
                Some(result.to_string())
            }
            _ => {
                self.pending.clear();
                self.buffer.push_str(kana);
                Some(kana.to_string())
            }
        }
    }

    /// 現在の未確定かな文字列を参照する。
    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// 直前の入力が濁点/半濁点の合成でバッファ末尾を置き換えたか参照する。
    ///
    /// 戻り値:
    /// * `bool`: 合成で置き換えた場合はtrue、濁点記号を追加した場合はfalse
    pub fn last_was_composition(&self) -> bool {
        self.last_was_composition
    }

    /// 未確定かな文字列の末尾を1文字削除する（BackSpace用）。
    pub fn backspace(&mut self) -> bool {
        self.pending.clear();
        self.buffer.pop().is_some()
    }

    /// 未確定かな文字列を確定して取り出す（Enter / 変換渡し用）。
    pub fn commit(&mut self) -> String {
        self.pending.clear();
        std::mem::take(&mut self.buffer)
    }

    /// 未確定入力をクリアする。
    pub fn clear(&mut self) {
        self.pending.clear();
        self.buffer.clear();
    }

    /// バッファの指定位置に文字列を挿入する。
    ///
    /// 引数:
    /// * `index`: 挿入位置（バッファ内の文字単位）
    /// * `text`: 挿入する文字列
    pub fn insert_str_at(&mut self, index: usize, text: &str) {
        let chars: Vec<char> = self.buffer.chars().collect();
        let index = index.min(chars.len());
        let inserted: Vec<char> = text.chars().collect();
        let mut result: Vec<char> = Vec::with_capacity(chars.len() + inserted.len());
        result.extend_from_slice(&chars[..index]);
        result.extend_from_slice(&inserted);
        result.extend_from_slice(&chars[index..]);
        self.buffer = result.into_iter().collect();
    }

    /// バッファの指定位置の文字に濁点/半濁点を合成する。
    ///
    /// 引数:
    /// * `index`: 対象の文字位置（バッファ内の文字単位）
    /// * `dakuten`: 濁点ならtrue、半濁点ならfalse
    ///
    /// 戻り値:
    /// * `Some(char)`: 合成後の文字
    /// * `None`: その位置の文字が合成対象でない
    pub fn replace_voiced_at(&mut self, index: usize, dakuten: bool) -> Option<char> {
        let mut chars: Vec<char> = self.buffer.chars().collect();
        let ch = *chars.get(index)?;
        let voiced = if dakuten {
            Self::to_dakuten(ch)
        } else {
            Self::to_handakuten(ch)
        };
        match voiced {
            Some(voiced) => {
                chars[index] = voiced;
                self.buffer = chars.into_iter().collect();
                self.last_was_composition = true;
                Some(voiced)
            }
            None => None,
        }
    }

    /// 直前の文字に濁点を合成する。合成した文字を返す（失敗時は濁点記号）。
    fn apply_dakuten(&mut self) -> char {
        if let Some(last) = self.buffer.pop() {
            if let Some(voiced) = Self::to_dakuten(last) {
                self.buffer.push(voiced);
                self.last_was_composition = true;
                return voiced;
            }
            self.buffer.push(last);
        }
        self.last_was_composition = false;
        self.buffer.push('゛');
        '゛'
    }

    /// 直前の文字に半濁点を合成する。合成した文字を返す（失敗時は半濁点記号）。
    fn apply_handakuten(&mut self) -> char {
        if let Some(last) = self.buffer.pop() {
            if let Some(semi_voiced) = Self::to_handakuten(last) {
                self.buffer.push(semi_voiced);
                self.last_was_composition = true;
                return semi_voiced;
            }
            self.buffer.push(last);
        }
        self.last_was_composition = false;
        self.buffer.push('゜');
        '゜'
    }

    /// ひらがなの濁音変換テーブル
    pub fn to_dakuten(ch: char) -> Option<char> {
        match ch {
            'か' => Some('が'),
            'き' => Some('ぎ'),
            'く' => Some('ぐ'),
            'け' => Some('げ'),
            'こ' => Some('ご'),
            'さ' => Some('ざ'),
            'し' => Some('じ'),
            'す' => Some('ず'),
            'せ' => Some('ぜ'),
            'そ' => Some('ぞ'),
            'た' => Some('だ'),
            'ち' => Some('ぢ'),
            'つ' => Some('づ'),
            'て' => Some('で'),
            'と' => Some('ど'),
            'は' => Some('ば'),
            'ひ' => Some('び'),
            'ふ' => Some('ぶ'),
            'へ' => Some('べ'),
            'ほ' => Some('ぼ'),
            'う' => Some('ゔ'),
            'カ' => Some('ガ'),
            'キ' => Some('ギ'),
            'ク' => Some('グ'),
            'ケ' => Some('ゲ'),
            'コ' => Some('ゴ'),
            'サ' => Some('ザ'),
            'シ' => Some('ジ'),
            'ス' => Some('ズ'),
            'セ' => Some('ゼ'),
            'ソ' => Some('ゾ'),
            'タ' => Some('ダ'),
            'チ' => Some('ヂ'),
            'ツ' => Some('ヅ'),
            'テ' => Some('デ'),
            'ト' => Some('ド'),
            'ハ' => Some('バ'),
            'ヒ' => Some('ビ'),
            'フ' => Some('ブ'),
            'ヘ' => Some('ベ'),
            'ホ' => Some('ボ'),
            'ウ' => Some('ヴ'),
            _ => None,
        }
    }

    /// ひらがなの半濁音変換テーブル
    pub fn to_handakuten(ch: char) -> Option<char> {
        match ch {
            'は' => Some('ぱ'),
            'ひ' => Some('ぴ'),
            'ふ' => Some('ぷ'),
            'へ' => Some('ぺ'),
            'ほ' => Some('ぽ'),
            'ハ' => Some('パ'),
            'ヒ' => Some('ピ'),
            'フ' => Some('プ'),
            'ヘ' => Some('ペ'),
            'ホ' => Some('ポ'),
            _ => None,
        }
    }

    /// JIS配列でのスキャンコードからかな文字への変換
    fn scan_to_kana_jis(&self, scan: u16, shift: bool) -> Option<&'static str> {
        match (scan, shift) {
            // 数字キー（Shiftで小書き・をなど）
            (0x02, false) => Some("ぬ"), // 1
            (0x02, true) => Some("ぬ"),  // Shift+1
            (0x03, false) => Some("ふ"), // 2
            (0x03, true) => Some("ふ"),  // Shift+2
            (0x04, false) => Some("あ"), // 3
            (0x04, true) => Some("ぁ"),  // Shift+3
            (0x05, false) => Some("う"), // 4
            (0x05, true) => Some("ぅ"),  // Shift+4
            (0x06, false) => Some("え"), // 5
            (0x06, true) => Some("ぇ"),  // Shift+5
            (0x07, false) => Some("お"), // 6
            (0x07, true) => Some("ぉ"),  // Shift+6
            (0x08, false) => Some("や"), // 7
            (0x08, true) => Some("ゃ"),  // Shift+7
            (0x09, false) => Some("ゆ"), // 8
            (0x09, true) => Some("ゅ"),  // Shift+8
            (0x0A, false) => Some("よ"), // 9
            (0x0A, true) => Some("ょ"),  // Shift+9
            (0x0B, false) => Some("わ"), // 0
            (0x0B, true) => Some("を"),  // Shift+0

            (0x0C, false) => Some("ほ"), // -
            (0x0C, true) => Some("ほ"),  // Shift+-
            (0x0D, false) => Some("へ"), // ^ / =
            (0x0D, true) => Some("へ"),  // Shift+^ / =

            // QWERTY行
            (0x10, false) => Some("た"), // Q
            (0x10, true) => Some("た"),  // Shift+Q
            (0x11, false) => Some("て"), // W
            (0x11, true) => Some("て"),  // Shift+W
            (0x12, false) => Some("い"), // E
            (0x12, true) => Some("ぃ"),  // Shift+E
            (0x13, false) => Some("す"), // R
            (0x13, true) => Some("す"),  // Shift+R
            (0x14, false) => Some("か"), // T
            (0x14, true) => Some("か"),  // Shift+T
            (0x15, false) => Some("ん"), // Y
            (0x15, true) => Some("ん"),  // Shift+Y
            (0x16, false) => Some("な"), // U
            (0x16, true) => Some("な"),  // Shift+U
            (0x17, false) => Some("に"), // I
            (0x17, true) => Some("に"),  // Shift+I
            (0x18, false) => Some("ら"), // O
            (0x18, true) => Some("ら"),  // Shift+O
            (0x19, false) => Some("せ"), // P
            (0x19, true) => Some("せ"),  // Shift+P

            // ASDF行
            (0x1E, false) => Some("ち"), // A
            (0x1E, true) => Some("ち"),  // Shift+A
            (0x1F, false) => Some("と"), // S
            (0x1F, true) => Some("と"),  // Shift+S
            (0x20, false) => Some("し"), // D
            (0x20, true) => Some("し"),  // Shift+D
            (0x21, false) => Some("は"), // F
            (0x21, true) => Some("は"),  // Shift+F
            (0x22, false) => Some("き"), // G
            (0x22, true) => Some("き"),  // Shift+G
            (0x23, false) => Some("く"), // H
            (0x23, true) => Some("く"),  // Shift+H
            (0x24, false) => Some("ま"), // J
            (0x24, true) => Some("ま"),  // Shift+J
            (0x25, false) => Some("の"), // K
            (0x25, true) => Some("の"),  // Shift+K
            (0x26, false) => Some("り"), // L
            (0x26, true) => Some("り"),  // Shift+L
            (0x27, false) => Some("れ"), // ; (セミコロン)
            (0x27, true) => Some("れ"),  // Shift+;
            (0x28, false) => Some("け"), // ' / : (アポストロフィ/コロン)
            (0x28, true) => Some("け"),  // Shift+' / :

            // ZXCV行
            (0x2C, false) => Some("つ"), // Z
            (0x2C, true) => Some("っ"),  // Shift+Z
            (0x2D, false) => Some("さ"), // X
            (0x2D, true) => Some("さ"),  // Shift+X
            (0x2E, false) => Some("そ"), // C
            (0x2E, true) => Some("そ"),  // Shift+C
            (0x2F, false) => Some("ひ"), // V
            (0x2F, true) => Some("ひ"),  // Shift+V
            (0x30, false) => Some("こ"), // B
            (0x30, true) => Some("こ"),  // Shift+B
            (0x31, false) => Some("み"), // N
            (0x31, true) => Some("み"),  // Shift+N
            (0x32, false) => Some("も"), // M
            (0x32, true) => Some("も"),  // Shift+M
            (0x33, false) => Some("ね"), // , (カンマ)
            (0x33, true) => Some("、"),  // Shift+,
            (0x34, false) => Some("る"), // . (ピリオド)
            (0x34, true) => Some("。"),  // Shift+.
            (0x35, false) => Some("め"), // / (スラッシュ)
            (0x35, true) => Some("・"),  // Shift+/

            // 特殊・記号キー
            (0x1A, false) => Some("゛"), // @ / ` 位置（濁点）
            (0x1A, true) => Some("゛"),  // Shift+@ / `
            (0x1B, false) => Some("゜"), // [ 位置（半濁点）
            (0x1B, true) => Some("「"),  // Shift+[
            (0x2B, false) => Some("む"), // ] 位置
            (0x2B, true) => Some("」"),  // Shift+]

            // JIS固有キー
            (0x29, false) => None,       // 半角/全角（かな出力なし）
            (0x29, true) => None,        // 半角/全角（かな出力なし）
            (0x73, false) => Some("ろ"), // JIS `\_: ろ
            (0x73, true) => Some("ろ"),  // JIS `\_: ろ
            (0x7D, false) => Some("ー"), // JIS ¥: ー
            (0x7D, true) => Some("ー"),  // JIS ¥: ー

            _ => None,
        }
    }

    /// US配列でのスキャンコードからかな文字への変換
    fn scan_to_kana_us(&self, scan: u16, shift: bool) -> Option<&'static str> {
        match (scan, shift) {
            // 最上段（`~ と 1..0 と -_ と =+）
            (0x29, false) => Some("ろ"), // ` (US配列のバッククォート/チルダ)
            (0x29, true) => Some("ろ"),  // Shift+` (~)
            (0x02, false) => Some("ぬ"), // 1
            (0x02, true) => Some("ぬ"),  // Shift+1
            (0x03, false) => Some("ふ"), // 2
            (0x03, true) => Some("ふ"),  // Shift+2
            (0x04, false) => Some("あ"), // 3
            (0x04, true) => Some("ぁ"),  // Shift+3
            (0x05, false) => Some("う"), // 4
            (0x05, true) => Some("ぅ"),  // Shift+4
            (0x06, false) => Some("え"), // 5
            (0x06, true) => Some("ぇ"),  // Shift+5
            (0x07, false) => Some("お"), // 6
            (0x07, true) => Some("ぉ"),  // Shift+6
            (0x08, false) => Some("や"), // 7
            (0x08, true) => Some("ゃ"),  // Shift+7
            (0x09, false) => Some("ゆ"), // 8
            (0x09, true) => Some("ゅ"),  // Shift+8
            (0x0A, false) => Some("よ"), // 9
            (0x0A, true) => Some("ょ"),  // Shift+9
            (0x0B, false) => Some("わ"), // 0
            (0x0B, true) => Some("を"),  // Shift+0
            (0x0C, false) => Some("ほ"), // -
            (0x0C, true) => Some("ー"),  // Shift+- (_)
            (0x0D, false) => Some("へ"), // =
            (0x0D, true) => Some("へ"),  // Shift+= (+)

            // QWERTY行 + [{ ]} \|
            (0x10, false) => Some("た"), // Q
            (0x10, true) => Some("た"),  // Shift+Q
            (0x11, false) => Some("て"), // W
            (0x11, true) => Some("て"),  // Shift+W
            (0x12, false) => Some("い"), // E
            (0x12, true) => Some("ぃ"),  // Shift+E
            (0x13, false) => Some("す"), // R
            (0x13, true) => Some("す"),  // Shift+R
            (0x14, false) => Some("か"), // T
            (0x14, true) => Some("か"),  // Shift+T
            (0x15, false) => Some("ん"), // Y
            (0x15, true) => Some("ん"),  // Shift+Y
            (0x16, false) => Some("な"), // U
            (0x16, true) => Some("な"),  // Shift+U
            (0x17, false) => Some("に"), // I
            (0x17, true) => Some("に"),  // Shift+I
            (0x18, false) => Some("ら"), // O
            (0x18, true) => Some("ら"),  // Shift+O
            (0x19, false) => Some("せ"), // P
            (0x19, true) => Some("せ"),  // Shift+P
            (0x1A, false) => Some("゛"), // [ (濁点)
            (0x1A, true) => Some("゛"),  // Shift+[ ({)
            (0x1B, false) => Some("゜"), // ] (半濁点)
            (0x1B, true) => Some("「"),  // Shift+] (})
            (0x2B, false) => Some("む"), // \ (US配列の\位置)
            (0x2B, true) => Some("」"),  // Shift+\ (|)

            // ASDF行 + ;: '"
            (0x1E, false) => Some("ち"), // A
            (0x1E, true) => Some("ち"),  // Shift+A
            (0x1F, false) => Some("と"), // S
            (0x1F, true) => Some("と"),  // Shift+S
            (0x20, false) => Some("し"), // D
            (0x20, true) => Some("し"),  // Shift+D
            (0x21, false) => Some("は"), // F
            (0x21, true) => Some("は"),  // Shift+F
            (0x22, false) => Some("き"), // G
            (0x22, true) => Some("き"),  // Shift+G
            (0x23, false) => Some("く"), // H
            (0x23, true) => Some("く"),  // Shift+H
            (0x24, false) => Some("ま"), // J
            (0x24, true) => Some("ま"),  // Shift+J
            (0x25, false) => Some("の"), // K
            (0x25, true) => Some("の"),  // Shift+K
            (0x26, false) => Some("り"), // L
            (0x26, true) => Some("り"),  // Shift+L
            (0x27, false) => Some("れ"), // ; (セミコロン)
            (0x27, true) => Some("れ"),  // Shift+; (:)
            (0x28, false) => Some("け"), // ' (アポストロフィ)
            (0x28, true) => Some("け"),  // Shift+' (")

            // ZXCV行 + ,< .> /?
            (0x2C, false) => Some("つ"), // Z
            (0x2C, true) => Some("っ"),  // Shift+Z
            (0x2D, false) => Some("さ"), // X
            (0x2D, true) => Some("さ"),  // Shift+X
            (0x2E, false) => Some("そ"), // C
            (0x2E, true) => Some("そ"),  // Shift+C
            (0x2F, false) => Some("ひ"), // V
            (0x2F, true) => Some("ひ"),  // Shift+V
            (0x30, false) => Some("こ"), // B
            (0x30, true) => Some("こ"),  // Shift+B
            (0x31, false) => Some("み"), // N
            (0x31, true) => Some("み"),  // Shift+N
            (0x32, false) => Some("も"), // M
            (0x32, true) => Some("も"),  // Shift+M
            (0x33, false) => Some("ね"), // , (カンマ)
            (0x33, true) => Some("、"),  // Shift+, (<)
            (0x34, false) => Some("る"), // . (ピリオド)
            (0x34, true) => Some("。"),  // Shift+. (>)
            (0x35, false) => Some("め"), // / (スラッシュ)
            (0x35, true) => Some("・"),  // Shift+/ (?)

            _ => None,
        }
    }
}

impl Default for KanaInput {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KanaLayout;

    #[test]
    fn test_kana_input_jis_basic() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x12, false, KanaLayout::Jis),
            Some("い".to_string())
        ); // E
        assert_eq!(
            input.input(0x17, false, KanaLayout::Jis),
            Some("に".to_string())
        ); // I
        assert_eq!(
            input.input(0x05, false, KanaLayout::Jis),
            Some("う".to_string())
        ); // 4
        assert_eq!(
            input.input(0x18, false, KanaLayout::Jis),
            Some("ら".to_string())
        ); // O

        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        ); // T
        assert_eq!(
            input.input(0x22, false, KanaLayout::Jis),
            Some("き".to_string())
        ); // G

        assert_eq!(
            input.input(0x2C, true, KanaLayout::Jis),
            Some("っ".to_string())
        ); // Shift+Z

        assert_eq!(
            input.input(0x35, false, KanaLayout::Jis),
            Some("め".to_string())
        ); // /
        assert_eq!(
            input.input(0x34, false, KanaLayout::Jis),
            Some("る".to_string())
        ); // .

        assert_eq!(input.buffer(), "いにうらかきっめる");
    }

    #[test]
    fn test_kana_input_us_basic() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x12, false, KanaLayout::Us),
            Some("い".to_string())
        ); // E
        assert_eq!(
            input.input(0x14, false, KanaLayout::Us),
            Some("か".to_string())
        ); // T
        assert_eq!(input.buffer(), "いか");
    }

    #[test]
    fn test_kana_input_us_specific_keys() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x29, false, KanaLayout::Us),
            Some("ろ".to_string())
        ); // `
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Us),
            Some("ほ".to_string())
        ); // -
        assert_eq!(
            input.input(0x0C, true, KanaLayout::Us),
            Some("ー".to_string())
        ); // _ (Shiftで長音)
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Us),
            Some("へ".to_string())
        ); // =
        assert_eq!(
            input.input(0x2B, false, KanaLayout::Us),
            Some("む".to_string())
        ); // \

        assert_eq!(input.buffer(), "ろほーへむ");
    }

    #[test]
    fn test_dakuten_and_handakuten_composition() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Us),
            Some("か".to_string())
        ); // T
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("が".to_string())
        ); // [
        assert_eq!(input.buffer(), "が");

        assert_eq!(
            input.input(0x21, false, KanaLayout::Us),
            Some("は".to_string())
        ); // F
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("ぱ".to_string())
        ); // ]
        assert_eq!(input.buffer(), "がぱ");
    }

    #[test]
    fn test_dakuten_jis_layout() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        ); // T
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        ); // @
        assert_eq!(input.buffer(), "が");

        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        ); // F
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        ); // [
        assert_eq!(input.buffer(), "がぱ");
    }

    #[test]
    fn test_shift_behavior_letter_keys() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x10, false, KanaLayout::Jis),
            Some("た".to_string())
        ); // Q
        assert_eq!(
            input.input(0x10, true, KanaLayout::Jis),
            Some("た".to_string())
        ); // Shift+Q
        assert_eq!(input.buffer(), "たた");

        input.clear();
        assert_eq!(
            input.input(0x12, false, KanaLayout::Jis),
            Some("い".to_string())
        ); // E
        assert_eq!(
            input.input(0x12, true, KanaLayout::Jis),
            Some("ぃ".to_string())
        ); // Shift+E で小書き
        assert_eq!(input.buffer(), "いぃ");
    }

    #[test]
    fn test_buffer_backspace_commit_and_clear() {
        let mut input = KanaInput::new();
        input.input(0x12, false, KanaLayout::Jis); // い
        input.input(0x17, false, KanaLayout::Jis); // に
        assert_eq!(input.buffer(), "いに");

        assert!(input.backspace());
        assert_eq!(input.buffer(), "い");

        assert_eq!(input.commit(), "い".to_string());
        assert_eq!(input.buffer(), "");

        input.input(0x16, false, KanaLayout::Jis); // な
        input.clear();
        assert_eq!(input.buffer(), "");
        assert!(!input.backspace());
    }

    #[test]
    fn test_unknown_key_returns_none() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        ); // F
        assert_eq!(input.input(0xFF, false, KanaLayout::Jis), None); // 存在しないスキャンコード
        assert_eq!(input.buffer(), "は");
    }

    #[test]
    fn test_dakuten_cleared_by_clear() {
        let mut input = KanaInput::new();
        input.input(0x14, false, KanaLayout::Jis); // か
        input.input(0x1A, false, KanaLayout::Jis); // 濁点 -> が
        assert_eq!(input.buffer(), "が");
        input.clear();
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_jis_alphabet_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x10, false, KanaLayout::Jis),
            Some("た".to_string())
        );
        assert_eq!(
            input.input(0x11, false, KanaLayout::Jis),
            Some("て".to_string())
        );
        assert_eq!(
            input.input(0x12, false, KanaLayout::Jis),
            Some("い".to_string())
        );
        assert_eq!(
            input.input(0x13, false, KanaLayout::Jis),
            Some("す".to_string())
        );
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x15, false, KanaLayout::Jis),
            Some("ん".to_string())
        );
        assert_eq!(
            input.input(0x16, false, KanaLayout::Jis),
            Some("な".to_string())
        );
        assert_eq!(
            input.input(0x17, false, KanaLayout::Jis),
            Some("に".to_string())
        );
        assert_eq!(
            input.input(0x18, false, KanaLayout::Jis),
            Some("ら".to_string())
        );
        assert_eq!(
            input.input(0x19, false, KanaLayout::Jis),
            Some("せ".to_string())
        );
        assert_eq!(
            input.input(0x1E, false, KanaLayout::Jis),
            Some("ち".to_string())
        );
        assert_eq!(
            input.input(0x1F, false, KanaLayout::Jis),
            Some("と".to_string())
        );
        assert_eq!(
            input.input(0x20, false, KanaLayout::Jis),
            Some("し".to_string())
        );
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x22, false, KanaLayout::Jis),
            Some("き".to_string())
        );
        assert_eq!(
            input.input(0x23, false, KanaLayout::Jis),
            Some("く".to_string())
        );
        assert_eq!(
            input.input(0x24, false, KanaLayout::Jis),
            Some("ま".to_string())
        );
        assert_eq!(
            input.input(0x25, false, KanaLayout::Jis),
            Some("の".to_string())
        );
        assert_eq!(
            input.input(0x26, false, KanaLayout::Jis),
            Some("り".to_string())
        );
        assert_eq!(
            input.input(0x2C, false, KanaLayout::Jis),
            Some("つ".to_string())
        );
        assert_eq!(
            input.input(0x2D, false, KanaLayout::Jis),
            Some("さ".to_string())
        );
        assert_eq!(
            input.input(0x2E, false, KanaLayout::Jis),
            Some("そ".to_string())
        );
        assert_eq!(
            input.input(0x2F, false, KanaLayout::Jis),
            Some("ひ".to_string())
        );
        assert_eq!(
            input.input(0x30, false, KanaLayout::Jis),
            Some("こ".to_string())
        );
        assert_eq!(
            input.input(0x31, false, KanaLayout::Jis),
            Some("み".to_string())
        );
        assert_eq!(
            input.input(0x32, false, KanaLayout::Jis),
            Some("も".to_string())
        );
        assert_eq!(
            input.buffer(),
            "たていすかんなにらせちとしはきくまのりつさそひこみも"
        );
    }

    #[test]
    fn test_kana_input_jis_alphabet_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x10, true, KanaLayout::Jis),
            Some("た".to_string())
        );
        assert_eq!(
            input.input(0x12, true, KanaLayout::Jis),
            Some("ぃ".to_string())
        );
        assert_eq!(
            input.input(0x2C, true, KanaLayout::Jis),
            Some("っ".to_string())
        );
        assert_eq!(input.buffer(), "たぃっ");
    }

    #[test]
    fn test_kana_input_jis_number_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x02, false, KanaLayout::Jis),
            Some("ぬ".to_string())
        );
        assert_eq!(
            input.input(0x03, false, KanaLayout::Jis),
            Some("ふ".to_string())
        );
        assert_eq!(
            input.input(0x04, false, KanaLayout::Jis),
            Some("あ".to_string())
        );
        assert_eq!(
            input.input(0x05, false, KanaLayout::Jis),
            Some("う".to_string())
        );
        assert_eq!(
            input.input(0x06, false, KanaLayout::Jis),
            Some("え".to_string())
        );
        assert_eq!(
            input.input(0x07, false, KanaLayout::Jis),
            Some("お".to_string())
        );
        assert_eq!(
            input.input(0x08, false, KanaLayout::Jis),
            Some("や".to_string())
        );
        assert_eq!(
            input.input(0x09, false, KanaLayout::Jis),
            Some("ゆ".to_string())
        );
        assert_eq!(
            input.input(0x0A, false, KanaLayout::Jis),
            Some("よ".to_string())
        );
        assert_eq!(
            input.input(0x0B, false, KanaLayout::Jis),
            Some("わ".to_string())
        );
        assert_eq!(input.buffer(), "ぬふあうえおやゆよわ");
    }

    #[test]
    fn test_kana_input_jis_number_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, true, KanaLayout::Jis),
            Some("ぁ".to_string())
        );
        assert_eq!(
            input.input(0x05, true, KanaLayout::Jis),
            Some("ぅ".to_string())
        );
        assert_eq!(
            input.input(0x06, true, KanaLayout::Jis),
            Some("ぇ".to_string())
        );
        assert_eq!(
            input.input(0x07, true, KanaLayout::Jis),
            Some("ぉ".to_string())
        );
        assert_eq!(
            input.input(0x08, true, KanaLayout::Jis),
            Some("ゃ".to_string())
        );
        assert_eq!(
            input.input(0x09, true, KanaLayout::Jis),
            Some("ゅ".to_string())
        );
        assert_eq!(
            input.input(0x0A, true, KanaLayout::Jis),
            Some("ょ".to_string())
        );
        assert_eq!(
            input.input(0x0B, true, KanaLayout::Jis),
            Some("を".to_string())
        );
        assert_eq!(input.buffer(), "ぁぅぇぉゃゅょを");
    }

    #[test]
    fn test_kana_input_jis_symbol_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Jis),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Jis),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x27, false, KanaLayout::Jis),
            Some("れ".to_string())
        );
        assert_eq!(
            input.input(0x28, false, KanaLayout::Jis),
            Some("け".to_string())
        );
        assert_eq!(
            input.input(0x33, false, KanaLayout::Jis),
            Some("ね".to_string())
        );
        assert_eq!(
            input.input(0x34, false, KanaLayout::Jis),
            Some("る".to_string())
        );
        assert_eq!(
            input.input(0x35, false, KanaLayout::Jis),
            Some("め".to_string())
        );
        assert_eq!(input.buffer(), "ほへれけねるめ");
    }

    #[test]
    fn test_kana_input_jis_symbol_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x33, true, KanaLayout::Jis),
            Some("、".to_string())
        );
        assert_eq!(
            input.input(0x34, true, KanaLayout::Jis),
            Some("。".to_string())
        );
        assert_eq!(input.buffer(), "、。");
    }

    #[test]
    fn test_kana_input_jis_special_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("゛".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("゜".to_string())
        );
        assert_eq!(
            input.input(0x2B, false, KanaLayout::Jis),
            Some("む".to_string())
        );
        assert_eq!(
            input.input(0x7D, false, KanaLayout::Jis),
            Some("ー".to_string())
        );
        assert_eq!(input.buffer(), "゛゜むー");
    }

    #[test]
    fn test_kana_input_jis_special_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1B, true, KanaLayout::Jis),
            Some("「".to_string())
        );
        assert_eq!(
            input.input(0x2B, true, KanaLayout::Jis),
            Some("」".to_string())
        );
        assert_eq!(input.buffer(), "「」");
    }

    #[test]
    fn test_kana_input_us_alphabet_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x10, false, KanaLayout::Us),
            Some("た".to_string())
        );
        assert_eq!(
            input.input(0x11, false, KanaLayout::Us),
            Some("て".to_string())
        );
        assert_eq!(
            input.input(0x12, false, KanaLayout::Us),
            Some("い".to_string())
        );
        assert_eq!(
            input.input(0x13, false, KanaLayout::Us),
            Some("す".to_string())
        );
        assert_eq!(
            input.input(0x14, false, KanaLayout::Us),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x15, false, KanaLayout::Us),
            Some("ん".to_string())
        );
        assert_eq!(
            input.input(0x16, false, KanaLayout::Us),
            Some("な".to_string())
        );
        assert_eq!(
            input.input(0x17, false, KanaLayout::Us),
            Some("に".to_string())
        );
        assert_eq!(
            input.input(0x18, false, KanaLayout::Us),
            Some("ら".to_string())
        );
        assert_eq!(
            input.input(0x19, false, KanaLayout::Us),
            Some("せ".to_string())
        );
        assert_eq!(
            input.input(0x1E, false, KanaLayout::Us),
            Some("ち".to_string())
        );
        assert_eq!(
            input.input(0x1F, false, KanaLayout::Us),
            Some("と".to_string())
        );
        assert_eq!(
            input.input(0x20, false, KanaLayout::Us),
            Some("し".to_string())
        );
        assert_eq!(
            input.input(0x21, false, KanaLayout::Us),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x22, false, KanaLayout::Us),
            Some("き".to_string())
        );
        assert_eq!(
            input.input(0x23, false, KanaLayout::Us),
            Some("く".to_string())
        );
        assert_eq!(
            input.input(0x24, false, KanaLayout::Us),
            Some("ま".to_string())
        );
        assert_eq!(
            input.input(0x25, false, KanaLayout::Us),
            Some("の".to_string())
        );
        assert_eq!(
            input.input(0x26, false, KanaLayout::Us),
            Some("り".to_string())
        );
        assert_eq!(
            input.input(0x2C, false, KanaLayout::Us),
            Some("つ".to_string())
        );
        assert_eq!(
            input.input(0x2D, false, KanaLayout::Us),
            Some("さ".to_string())
        );
        assert_eq!(
            input.input(0x2E, false, KanaLayout::Us),
            Some("そ".to_string())
        );
        assert_eq!(
            input.input(0x2F, false, KanaLayout::Us),
            Some("ひ".to_string())
        );
        assert_eq!(
            input.input(0x30, false, KanaLayout::Us),
            Some("こ".to_string())
        );
        assert_eq!(
            input.input(0x31, false, KanaLayout::Us),
            Some("み".to_string())
        );
        assert_eq!(
            input.input(0x32, false, KanaLayout::Us),
            Some("も".to_string())
        );
        assert_eq!(
            input.buffer(),
            "たていすかんなにらせちとしはきくまのりつさそひこみも"
        );
    }

    #[test]
    fn test_kana_input_us_alphabet_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x10, true, KanaLayout::Us),
            Some("た".to_string())
        );
        assert_eq!(
            input.input(0x12, true, KanaLayout::Us),
            Some("ぃ".to_string())
        );
        assert_eq!(
            input.input(0x2C, true, KanaLayout::Us),
            Some("っ".to_string())
        );
        assert_eq!(input.buffer(), "たぃっ");
    }

    #[test]
    fn test_kana_input_us_number_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x02, false, KanaLayout::Us),
            Some("ぬ".to_string())
        );
        assert_eq!(
            input.input(0x03, false, KanaLayout::Us),
            Some("ふ".to_string())
        );
        assert_eq!(
            input.input(0x04, false, KanaLayout::Us),
            Some("あ".to_string())
        );
        assert_eq!(
            input.input(0x05, false, KanaLayout::Us),
            Some("う".to_string())
        );
        assert_eq!(
            input.input(0x06, false, KanaLayout::Us),
            Some("え".to_string())
        );
        assert_eq!(
            input.input(0x07, false, KanaLayout::Us),
            Some("お".to_string())
        );
        assert_eq!(
            input.input(0x08, false, KanaLayout::Us),
            Some("や".to_string())
        );
        assert_eq!(
            input.input(0x09, false, KanaLayout::Us),
            Some("ゆ".to_string())
        );
        assert_eq!(
            input.input(0x0A, false, KanaLayout::Us),
            Some("よ".to_string())
        );
        assert_eq!(
            input.input(0x0B, false, KanaLayout::Us),
            Some("わ".to_string())
        );
        assert_eq!(input.buffer(), "ぬふあうえおやゆよわ");
    }

    #[test]
    fn test_kana_input_us_number_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, true, KanaLayout::Us),
            Some("ぁ".to_string())
        );
        assert_eq!(
            input.input(0x05, true, KanaLayout::Us),
            Some("ぅ".to_string())
        );
        assert_eq!(
            input.input(0x06, true, KanaLayout::Us),
            Some("ぇ".to_string())
        );
        assert_eq!(
            input.input(0x07, true, KanaLayout::Us),
            Some("ぉ".to_string())
        );
        assert_eq!(
            input.input(0x08, true, KanaLayout::Us),
            Some("ゃ".to_string())
        );
        assert_eq!(
            input.input(0x09, true, KanaLayout::Us),
            Some("ゅ".to_string())
        );
        assert_eq!(
            input.input(0x0A, true, KanaLayout::Us),
            Some("ょ".to_string())
        );
        assert_eq!(
            input.input(0x0B, true, KanaLayout::Us),
            Some("を".to_string())
        );
        assert_eq!(input.buffer(), "ぁぅぇぉゃゅょを");
    }

    #[test]
    fn test_kana_input_us_symbol_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Us),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Us),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x27, false, KanaLayout::Us),
            Some("れ".to_string())
        );
        assert_eq!(
            input.input(0x28, false, KanaLayout::Us),
            Some("け".to_string())
        );
        assert_eq!(
            input.input(0x33, false, KanaLayout::Us),
            Some("ね".to_string())
        );
        assert_eq!(
            input.input(0x34, false, KanaLayout::Us),
            Some("る".to_string())
        );
        assert_eq!(
            input.input(0x35, false, KanaLayout::Us),
            Some("め".to_string())
        );
        assert_eq!(input.buffer(), "ほへれけねるめ");
    }

    #[test]
    fn test_kana_input_us_symbol_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x33, true, KanaLayout::Us),
            Some("、".to_string())
        );
        assert_eq!(
            input.input(0x34, true, KanaLayout::Us),
            Some("。".to_string())
        );
        assert_eq!(input.buffer(), "、。");
    }

    #[test]
    fn test_kana_input_us_special_keys_no_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x29, false, KanaLayout::Us),
            Some("ろ".to_string())
        );
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Us),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Us),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("べ".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("゜".to_string())
        );
        assert_eq!(
            input.input(0x2B, false, KanaLayout::Us),
            Some("む".to_string())
        );
        assert_eq!(input.buffer(), "ろほべ゜む");
    }

    #[test]
    fn test_kana_input_us_special_keys_shift() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, true, KanaLayout::Us),
            Some("ー".to_string())
        );
        assert_eq!(
            input.input(0x0D, true, KanaLayout::Us),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1A, true, KanaLayout::Us),
            Some("べ".to_string())
        );
        assert_eq!(
            input.input(0x1B, true, KanaLayout::Us),
            Some("「".to_string())
        );
        assert_eq!(
            input.input(0x2B, true, KanaLayout::Us),
            Some("」".to_string())
        );
        assert_eq!(input.buffer(), "ーべ「」");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ka_to_ga() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        );
        assert_eq!(input.buffer(), "が");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ki_to_gi() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x22, false, KanaLayout::Jis),
            Some("き".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ぎ".to_string())
        );
        assert_eq!(input.buffer(), "ぎ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ku_to_gu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x23, false, KanaLayout::Jis),
            Some("く".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ぐ".to_string())
        );
        assert_eq!(input.buffer(), "ぐ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ke_to_ge() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x28, false, KanaLayout::Jis),
            Some("け".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("げ".to_string())
        );
        assert_eq!(input.buffer(), "げ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ko_to_go() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x30, false, KanaLayout::Jis),
            Some("こ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ご".to_string())
        );
        assert_eq!(input.buffer(), "ご");
    }

    #[test]
    fn test_kana_input_jis_dakuten_sa_to_za() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2D, false, KanaLayout::Jis),
            Some("さ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ざ".to_string())
        );
        assert_eq!(input.buffer(), "ざ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_shi_to_ji() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x20, false, KanaLayout::Jis),
            Some("し".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("じ".to_string())
        );
        assert_eq!(input.buffer(), "じ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_su_to_zu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x13, false, KanaLayout::Jis),
            Some("す".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ず".to_string())
        );
        assert_eq!(input.buffer(), "ず");
    }

    #[test]
    fn test_kana_input_jis_dakuten_so_to_zo() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2E, false, KanaLayout::Jis),
            Some("そ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ぞ".to_string())
        );
        assert_eq!(input.buffer(), "ぞ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ta_to_da() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1F, false, KanaLayout::Jis),
            Some("と".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ど".to_string())
        );
        assert_eq!(input.buffer(), "ど");
    }

    #[test]
    fn test_kana_input_jis_dakuten_chi_to_dji() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1E, false, KanaLayout::Jis),
            Some("ち".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ぢ".to_string())
        );
        assert_eq!(input.buffer(), "ぢ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_tsu_to_dzu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2C, false, KanaLayout::Jis),
            Some("つ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("づ".to_string())
        );
        assert_eq!(input.buffer(), "づ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_te_to_de() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x11, false, KanaLayout::Jis),
            Some("て".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("で".to_string())
        );
        assert_eq!(input.buffer(), "で");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ha_to_ba() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ば".to_string())
        );
        assert_eq!(input.buffer(), "ば");
    }

    #[test]
    fn test_kana_input_jis_dakuten_he_to_be() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Jis),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("べ".to_string())
        );
        assert_eq!(input.buffer(), "べ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_ho_to_bo() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Jis),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ぼ".to_string())
        );
        assert_eq!(input.buffer(), "ぼ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_u_to_vu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x05, false, KanaLayout::Jis),
            Some("う".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("ゔ".to_string())
        );
        assert_eq!(input.buffer(), "ゔ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ka_to_ga() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Us),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("が".to_string())
        );
        assert_eq!(input.buffer(), "が");
    }

    #[test]
    fn test_kana_input_us_dakuten_ki_to_gi() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x22, false, KanaLayout::Us),
            Some("き".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ぎ".to_string())
        );
        assert_eq!(input.buffer(), "ぎ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ku_to_gu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x23, false, KanaLayout::Us),
            Some("く".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ぐ".to_string())
        );
        assert_eq!(input.buffer(), "ぐ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ke_to_ge() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x28, false, KanaLayout::Us),
            Some("け".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("げ".to_string())
        );
        assert_eq!(input.buffer(), "げ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ko_to_go() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x30, false, KanaLayout::Us),
            Some("こ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ご".to_string())
        );
        assert_eq!(input.buffer(), "ご");
    }

    #[test]
    fn test_kana_input_us_dakuten_sa_to_za() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2D, false, KanaLayout::Us),
            Some("さ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ざ".to_string())
        );
        assert_eq!(input.buffer(), "ざ");
    }

    #[test]
    fn test_kana_input_us_dakuten_shi_to_ji() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x20, false, KanaLayout::Us),
            Some("し".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("じ".to_string())
        );
        assert_eq!(input.buffer(), "じ");
    }

    #[test]
    fn test_kana_input_us_dakuten_su_to_zu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x13, false, KanaLayout::Us),
            Some("す".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ず".to_string())
        );
        assert_eq!(input.buffer(), "ず");
    }

    #[test]
    fn test_kana_input_us_dakuten_so_to_zo() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2E, false, KanaLayout::Us),
            Some("そ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ぞ".to_string())
        );
        assert_eq!(input.buffer(), "ぞ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ta_to_da() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1F, false, KanaLayout::Us),
            Some("と".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ど".to_string())
        );
        assert_eq!(input.buffer(), "ど");
    }

    #[test]
    fn test_kana_input_us_dakuten_chi_to_dji() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1E, false, KanaLayout::Us),
            Some("ち".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ぢ".to_string())
        );
        assert_eq!(input.buffer(), "ぢ");
    }

    #[test]
    fn test_kana_input_us_dakuten_tsu_to_dzu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2C, false, KanaLayout::Us),
            Some("つ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("づ".to_string())
        );
        assert_eq!(input.buffer(), "づ");
    }

    #[test]
    fn test_kana_input_us_dakuten_te_to_de() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x11, false, KanaLayout::Us),
            Some("て".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("で".to_string())
        );
        assert_eq!(input.buffer(), "で");
    }

    #[test]
    fn test_kana_input_us_dakuten_ha_to_ba() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Us),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ば".to_string())
        );
        assert_eq!(input.buffer(), "ば");
    }

    #[test]
    fn test_kana_input_us_dakuten_he_to_be() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Us),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("べ".to_string())
        );
        assert_eq!(input.buffer(), "べ");
    }

    #[test]
    fn test_kana_input_us_dakuten_ho_to_bo() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Us),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ぼ".to_string())
        );
        assert_eq!(input.buffer(), "ぼ");
    }

    #[test]
    fn test_kana_input_us_dakuten_u_to_vu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x05, false, KanaLayout::Us),
            Some("う".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("ゔ".to_string())
        );
        assert_eq!(input.buffer(), "ゔ");
    }

    #[test]
    fn test_kana_input_jis_handakuten_ha_to_pa() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
    }

    #[test]
    fn test_kana_input_jis_handakuten_hi_to_pi() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
    }

    #[test]
    fn test_kana_input_jis_handakuten_fu_to_pu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
    }

    #[test]
    fn test_kana_input_jis_handakuten_he_to_pe() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Jis),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぺ".to_string())
        );
        assert_eq!(input.buffer(), "ぺ");
    }

    #[test]
    fn test_kana_input_jis_handakuten_ho_to_po() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Jis),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぽ".to_string())
        );
        assert_eq!(input.buffer(), "ぽ");
    }

    #[test]
    fn test_kana_input_us_handakuten_ha_to_pa() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Us),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
    }

    #[test]
    fn test_kana_input_us_handakuten_he_to_pe() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0D, false, KanaLayout::Us),
            Some("へ".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("ぺ".to_string())
        );
        assert_eq!(input.buffer(), "ぺ");
    }

    #[test]
    fn test_kana_input_us_handakuten_ho_to_po() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, false, KanaLayout::Us),
            Some("ほ".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("ぽ".to_string())
        );
        assert_eq!(input.buffer(), "ぽ");
    }

    #[test]
    fn test_kana_input_jis_dakuten_non_target_appends_mark() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, false, KanaLayout::Jis),
            Some("あ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("゛".to_string())
        );
        assert_eq!(input.buffer(), "あ゛");
    }

    #[test]
    fn test_kana_input_us_dakuten_non_target_appends_mark() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, false, KanaLayout::Us),
            Some("あ".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Us),
            Some("゛".to_string())
        );
        assert_eq!(input.buffer(), "あ゛");
    }

    #[test]
    fn test_kana_input_jis_handakuten_non_target_appends_mark() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("゜".to_string())
        );
        assert_eq!(input.buffer(), "か゜");
    }

    #[test]
    fn test_kana_input_us_handakuten_non_target_appends_mark() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Us),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Us),
            Some("゜".to_string())
        );
        assert_eq!(input.buffer(), "か゜");
    }

    #[test]
    fn test_kana_input_consecutive_dakuten_marks() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        );
        assert_eq!(input.buffer(), "が");
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("゛".to_string())
        );
        assert_eq!(input.buffer(), "が゛");
    }

    #[test]
    fn test_kana_input_consecutive_handakuten_marks() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("゜".to_string())
        );
        assert_eq!(input.buffer(), "ぱ゜");
    }

    #[test]
    fn test_kana_input_dakuten_then_backspace_removes_voiced() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        );
        assert_eq!(input.buffer(), "が");
        assert!(input.backspace());
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_handakuten_then_backspace_removes_semi_voiced() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
        assert!(input.backspace());
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_dakuten_then_clear_clears() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        );
        assert_eq!(input.buffer(), "が");
        input.clear();
        assert_eq!(input.buffer(), "");
        assert!(!input.backspace());
    }

    #[test]
    fn test_kana_input_handakuten_then_clear_clears() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.buffer(), "ぱ");
        input.clear();
        assert_eq!(input.buffer(), "");
        assert!(!input.backspace());
    }

    #[test]
    fn test_kana_input_commit_returns_voiced() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(
            input.input(0x1A, false, KanaLayout::Jis),
            Some("が".to_string())
        );
        assert_eq!(input.commit(), "が".to_string());
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_commit_returns_semi_voiced() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x21, false, KanaLayout::Jis),
            Some("は".to_string())
        );
        assert_eq!(
            input.input(0x1B, false, KanaLayout::Jis),
            Some("ぱ".to_string())
        );
        assert_eq!(input.commit(), "ぱ".to_string());
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_a() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, true, KanaLayout::Jis),
            Some("ぁ".to_string())
        );
        assert_eq!(input.buffer(), "ぁ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_e() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x12, true, KanaLayout::Jis),
            Some("ぃ".to_string())
        );
        assert_eq!(input.buffer(), "ぃ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_u() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x05, true, KanaLayout::Jis),
            Some("ぅ".to_string())
        );
        assert_eq!(input.buffer(), "ぅ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_e2() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x06, true, KanaLayout::Jis),
            Some("ぇ".to_string())
        );
        assert_eq!(input.buffer(), "ぇ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_o() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x07, true, KanaLayout::Jis),
            Some("ぉ".to_string())
        );
        assert_eq!(input.buffer(), "ぉ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_ya() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x08, true, KanaLayout::Jis),
            Some("ゃ".to_string())
        );
        assert_eq!(input.buffer(), "ゃ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_yu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x09, true, KanaLayout::Jis),
            Some("ゅ".to_string())
        );
        assert_eq!(input.buffer(), "ゅ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_yo() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0A, true, KanaLayout::Jis),
            Some("ょ".to_string())
        );
        assert_eq!(input.buffer(), "ょ");
    }

    #[test]
    fn test_kana_input_jis_small_kana_shift_zu() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x2C, true, KanaLayout::Jis),
            Some("っ".to_string())
        );
        assert_eq!(input.buffer(), "っ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_3() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x04, true, KanaLayout::Us),
            Some("ぁ".to_string())
        );
        assert_eq!(input.buffer(), "ぁ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_4() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x05, true, KanaLayout::Us),
            Some("ぅ".to_string())
        );
        assert_eq!(input.buffer(), "ぅ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_5() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x06, true, KanaLayout::Us),
            Some("ぇ".to_string())
        );
        assert_eq!(input.buffer(), "ぇ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_6() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x07, true, KanaLayout::Us),
            Some("ぉ".to_string())
        );
        assert_eq!(input.buffer(), "ぉ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_7() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x08, true, KanaLayout::Us),
            Some("ゃ".to_string())
        );
        assert_eq!(input.buffer(), "ゃ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_8() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x09, true, KanaLayout::Us),
            Some("ゅ".to_string())
        );
        assert_eq!(input.buffer(), "ゅ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_9() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0A, true, KanaLayout::Us),
            Some("ょ".to_string())
        );
        assert_eq!(input.buffer(), "ょ");
    }

    #[test]
    fn test_kana_input_us_small_kana_shift_0() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0B, true, KanaLayout::Us),
            Some("を".to_string())
        );
        assert_eq!(input.buffer(), "を");
    }

    #[test]
    fn test_kana_input_jis_shift_comma_period() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x33, true, KanaLayout::Jis),
            Some("、".to_string())
        );
        assert_eq!(
            input.input(0x34, true, KanaLayout::Jis),
            Some("。".to_string())
        );
        assert_eq!(input.buffer(), "、。");
    }

    #[test]
    fn test_kana_input_us_shift_comma_period() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x33, true, KanaLayout::Us),
            Some("、".to_string())
        );
        assert_eq!(
            input.input(0x34, true, KanaLayout::Us),
            Some("。".to_string())
        );
        assert_eq!(input.buffer(), "、。");
    }

    #[test]
    fn test_kana_input_us_shift_minus_long_vowel() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x0C, true, KanaLayout::Us),
            Some("ー".to_string())
        );
        assert_eq!(input.buffer(), "ー");
    }

    #[test]
    fn test_kana_input_us_shift_bracket_brackets() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x1A, true, KanaLayout::Us),
            Some("゛".to_string())
        );
        assert_eq!(
            input.input(0x1B, true, KanaLayout::Us),
            Some("「".to_string())
        );
        assert_eq!(input.buffer(), "゛「");
    }

    #[test]
    fn test_kana_input_unknown_vk_returns_none() {
        let mut input = KanaInput::new();
        assert_eq!(input.input(0xFF, false, KanaLayout::Jis), None);
        assert_eq!(input.input(0xFF, false, KanaLayout::Us), None);
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_unknown_vk_after_input_buffer_preserved() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x14, false, KanaLayout::Jis),
            Some("か".to_string())
        );
        assert_eq!(input.input(0xFF, false, KanaLayout::Jis), None);
        assert_eq!(input.buffer(), "か");
    }

    #[test]
    fn test_kana_input_jis_and_us_differ_for_same_vk() {
        let mut jis = KanaInput::new();
        let mut us = KanaInput::new();
        assert_eq!(
            jis.input(0x1A, false, KanaLayout::Jis),
            Some("゛".to_string())
        );
        assert_eq!(
            us.input(0x29, false, KanaLayout::Us),
            Some("ろ".to_string())
        );
        assert_eq!(jis.buffer(), "゛");
        assert_eq!(us.buffer(), "ろ");
    }

    #[test]
    fn test_kana_input_buffer_accumulates_multiple_inputs() {
        let mut input = KanaInput::new();
        input.input(0x14, false, KanaLayout::Jis);
        input.input(0x22, false, KanaLayout::Jis);
        input.input(0x23, false, KanaLayout::Jis);
        assert_eq!(input.buffer(), "かきく");
    }

    #[test]
    fn test_kana_input_new_instance_empty_buffer() {
        let input = KanaInput::new();
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_default_empty_buffer() {
        let input = KanaInput::default();
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_backspace_on_empty_returns_false() {
        let mut input = KanaInput::new();
        assert!(!input.backspace());
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_commit_on_empty_returns_empty() {
        let mut input = KanaInput::new();
        assert_eq!(input.commit(), "");
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_clear_resets_after_dakuten_and_normal() {
        let mut input = KanaInput::new();
        input.input(0x14, false, KanaLayout::Jis);
        input.input(0x1A, false, KanaLayout::Jis);
        assert_eq!(input.buffer(), "が");
        input.clear();
        input.input(0x12, false, KanaLayout::Jis);
        assert_eq!(input.buffer(), "い");
    }

    #[test]
    fn test_kana_input_jis_half_width_full_width_no_kana() {
        let mut input = KanaInput::new();
        assert_eq!(input.input(0x29, false, KanaLayout::Jis), None);
        assert_eq!(input.input(0x29, true, KanaLayout::Jis), None);
        assert_eq!(input.buffer(), "");
    }

    #[test]
    fn test_kana_input_us_backquote_returns_ro() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x29, false, KanaLayout::Us),
            Some("ろ".to_string())
        );
        assert_eq!(
            input.input(0x29, true, KanaLayout::Us),
            Some("ろ".to_string())
        );
        assert_eq!(input.buffer(), "ろろ");
    }

    #[test]
    fn test_kana_input_jis_yen_returns_long_vowel() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x7D, false, KanaLayout::Jis),
            Some("ー".to_string())
        );
        assert_eq!(
            input.input(0x7D, true, KanaLayout::Jis),
            Some("ー".to_string())
        );
        assert_eq!(input.buffer(), "ーー");
    }

    #[test]
    fn test_kana_input_jis_backslash_returns_ro() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x73, false, KanaLayout::Jis),
            Some("ろ".to_string())
        );
        assert_eq!(
            input.input(0x73, true, KanaLayout::Jis),
            Some("ろ".to_string())
        );
        assert_eq!(input.buffer(), "ろろ");
    }

    #[test]
    fn test_kana_input_us_shift_slash_dot() {
        let mut input = KanaInput::new();
        assert_eq!(
            input.input(0x35, true, KanaLayout::Us),
            Some("・".to_string())
        );
        assert_eq!(input.buffer(), "・");
    }
}
