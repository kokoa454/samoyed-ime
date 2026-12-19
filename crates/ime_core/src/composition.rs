/// 未確定文字列とカーソル位置を管理する構造体
#[derive(Clone, PartialEq, Eq)]
pub struct Composition {
    content_units: Vec<char>, // 未確定文字列
    cursor_pos: usize,        // 未確定文字列のカーソル位置
}

impl Composition {
    /// コンストラクタ。
    pub fn new() -> Self {
        Self {
            content_units: Vec::new(),
            cursor_pos: 0,
        }
    }

    /// 未確定文字列を取得する。
    ///
    /// 戻り値:
    /// * `&[char]`: 未確定文字列
    pub fn get_content_units(&self) -> &[char] {
        &self.content_units
    }

    /// 文字をカーソル位置に挿入する。
    ///
    /// 引数:
    /// * `input`: 挿入する文字
    pub fn insert(&mut self, input: char) {
        self.content_units.insert(self.cursor_pos, input);
        self.cursor_pos += 1;
    }

    /// カーソルの直前の文字を削除する。
    pub fn backspace(&mut self) {
        if self.cursor_pos > 0 {
            self.cursor_pos -= 1;
            self.content_units.remove(self.cursor_pos);
        }
    }

    /// カーソルの直後の文字を削除する。
    pub fn delete(&mut self) {
        if self.cursor_pos < self.content_units.len() {
            self.content_units.remove(self.cursor_pos);
        }
    }

    /// 指定位置に文字を挿入する。カーソルが挿入位置以降なら後ろへずれる。
    ///
    /// 引数:
    /// * `index`: 挿入位置（コンテンツ単位）
    /// * `input`: 挿入する文字
    pub fn insert_at(&mut self, index: usize, input: char) {
        let index = index.min(self.content_units.len());
        self.content_units.insert(index, input);
        if index <= self.cursor_pos {
            self.cursor_pos += 1;
        }
    }

    /// 指定位置の文字を置き換える。
    ///
    /// 引数:
    /// * `index`: 置き換え位置（コンテンツ単位）
    /// * `input`: 置き換える文字
    ///
    /// 戻り値:
    /// * `true`: 置き換えた
    /// * `false`: 位置が範囲外だった
    pub fn replace_at(&mut self, index: usize, input: char) -> bool {
        if index < self.content_units.len() {
            self.content_units[index] = input;
            true
        } else {
            false
        }
    }

    /// 未確定文字列をクリアする。
    pub fn clear(&mut self) {
        self.content_units.clear();
        self.cursor_pos = 0;
    }

    /// 未確定文字列の長さを取得する。
    ///
    /// 戻り値:
    /// * `usize`: 未確定文字列の長さ
    pub fn get_content_units_len(&self) -> usize {
        self.content_units.len()
    }

    /// カーソルを右に移動させる。
    pub fn move_cursor_right(&mut self) {
        if self.cursor_pos < self.content_units.len() {
            self.cursor_pos += 1;
        }
    }

    /// カーソルを左に移動させる。
    pub fn move_cursor_left(&mut self) {
        if self.cursor_pos > 0 {
            self.cursor_pos -= 1;
        }
    }

    /// カーソルを先頭に移動させる。
    pub fn move_cursor_to_head(&mut self) {
        self.cursor_pos = 0;
    }

    /// カーソルを末尾に移動させる。
    pub fn move_cursor_to_tail(&mut self) {
        self.cursor_pos = self.content_units.len();
    }

    /// カーソル位置を取得する。
    ///
    /// 戻り値:
    /// * `usize`: カーソル位置
    pub fn get_cursor_pos(&self) -> usize {
        self.cursor_pos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composition_to_string(composition: &Composition) -> String {
        composition.get_content_units().iter().collect()
    }

    #[test]
    fn test_new() {
        let composition = Composition::new();

        assert_eq!(composition_to_string(&composition), "");
        assert_eq!(composition.get_content_units_len(), 0);
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_insert() {
        let mut composition = Composition::new();

        composition.insert('あ');

        assert_eq!(composition_to_string(&composition), "あ");
        assert_eq!(composition.get_content_units_len(), 1);
        assert_eq!(composition.get_cursor_pos(), 1);
    }

    #[test]
    fn test_insert_multiple() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        assert_eq!(composition_to_string(&composition), "あいう");
        assert_eq!(composition.get_content_units_len(), 3);
        assert_eq!(composition.get_cursor_pos(), 3);
    }

    #[test]
    fn test_insert_at_middle() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('う');

        composition.move_cursor_left();
        composition.insert('い');

        assert_eq!(composition_to_string(&composition), "あいう");
        assert_eq!(composition.get_cursor_pos(), 2);
    }

    #[test]
    fn test_backspace() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.backspace();

        assert_eq!(composition_to_string(&composition), "あい");
        assert_eq!(composition.get_cursor_pos(), 2);
    }

    #[test]
    fn test_backspace_at_head_does_nothing() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.move_cursor_to_head();

        composition.backspace();

        assert_eq!(composition_to_string(&composition), "あい");
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_backspace_in_middle() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_left();
        composition.backspace();

        assert_eq!(composition_to_string(&composition), "あう");
        assert_eq!(composition.get_cursor_pos(), 1);
    }

    #[test]
    fn test_delete() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();
        composition.delete();

        assert_eq!(composition_to_string(&composition), "いう");
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_delete_at_tail_does_nothing() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');

        composition.move_cursor_to_tail();
        composition.delete();

        assert_eq!(composition_to_string(&composition), "あい");
        assert_eq!(composition.get_cursor_pos(), 2);
    }

    #[test]
    fn test_delete_in_middle() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();
        composition.move_cursor_right();
        composition.delete();

        assert_eq!(composition_to_string(&composition), "あう");
        assert_eq!(composition.get_cursor_pos(), 1);
    }

    #[test]
    fn test_clear() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.clear();

        assert_eq!(composition_to_string(&composition), "");
        assert_eq!(composition.get_content_units_len(), 0);
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_move_cursor_right() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();

        composition.move_cursor_right();
        assert_eq!(composition.get_cursor_pos(), 1);

        composition.move_cursor_right();
        assert_eq!(composition.get_cursor_pos(), 2);

        composition.move_cursor_right();
        assert_eq!(composition.get_cursor_pos(), 3);
    }

    #[test]
    fn test_move_cursor_right_at_tail_does_nothing() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');

        composition.move_cursor_to_tail();
        composition.move_cursor_right();

        assert_eq!(composition.get_cursor_pos(), 2);
    }

    #[test]
    fn test_move_cursor_left() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_tail();

        composition.move_cursor_left();
        assert_eq!(composition.get_cursor_pos(), 2);

        composition.move_cursor_left();
        assert_eq!(composition.get_cursor_pos(), 1);

        composition.move_cursor_left();
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_move_cursor_left_at_head_does_nothing() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');

        composition.move_cursor_to_head();
        composition.move_cursor_left();

        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_move_cursor_to_head() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();

        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_move_cursor_to_tail() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();
        composition.move_cursor_to_tail();

        assert_eq!(composition.get_cursor_pos(), 3);
    }

    #[test]
    fn test_insert_delete_and_move_cursor() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('う');

        composition.move_cursor_left();

        composition.insert('い');

        assert_eq!(composition_to_string(&composition), "あいう");
        assert_eq!(composition.get_cursor_pos(), 2);

        composition.move_cursor_left();

        composition.delete();

        assert_eq!(composition_to_string(&composition), "あう");
        assert_eq!(composition.get_cursor_pos(), 1);

        composition.move_cursor_to_head();

        composition.delete();

        assert_eq!(composition_to_string(&composition), "う");
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_backspace_and_delete_together() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_left();

        composition.backspace();

        assert_eq!(composition_to_string(&composition), "あう");
        assert_eq!(composition.get_cursor_pos(), 1);

        composition.delete();

        assert_eq!(composition_to_string(&composition), "あ");
        assert_eq!(composition.get_cursor_pos(), 1);
    }

    #[test]
    fn test_empty_composition_operations() {
        let mut composition = Composition::new();

        composition.backspace();
        composition.delete();
        composition.move_cursor_left();
        composition.move_cursor_right();
        composition.move_cursor_to_head();
        composition.move_cursor_to_tail();

        assert_eq!(composition_to_string(&composition), "");
        assert_eq!(composition.get_content_units_len(), 0);
        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_cursor_never_exceeds_length() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        for _ in 0..10 {
            composition.move_cursor_right();
        }

        assert_eq!(composition.get_cursor_pos(), 3);
    }

    #[test]
    fn test_cursor_never_becomes_negative() {
        let mut composition = Composition::new();

        composition.insert('あ');
        composition.insert('い');
        composition.insert('う');

        composition.move_cursor_to_head();

        for _ in 0..10 {
            composition.move_cursor_left();
        }

        assert_eq!(composition.get_cursor_pos(), 0);
    }

    #[test]
    fn test_unicode_characters() {
        let mut composition = Composition::new();

        composition.insert('漢');
        composition.insert('字');
        composition.insert('😀');

        assert_eq!(composition_to_string(&composition), "漢字😀");
        assert_eq!(composition.get_content_units_len(), 3);
        assert_eq!(composition.get_cursor_pos(), 3);

        composition.backspace();

        assert_eq!(composition_to_string(&composition), "漢字");
        assert_eq!(composition.get_cursor_pos(), 2);
    }
}
