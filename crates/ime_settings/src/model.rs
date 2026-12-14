use std::io;
use std::path::{Path, PathBuf};

/// 入力方式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputStyle {
    #[default]
    Romaji, // ローマ字入力
    Kana, // かな入力
}

impl InputStyle {
    /// 入力方式の表示名を取得する。
    ///
    /// 戻り値:
    /// * `&'static str`: 入力方式の表示名
    pub fn label(self) -> &'static str {
        match self {
            Self::Romaji => "ローマ字入力",
            Self::Kana => "かな入力",
        }
    }

    /// 設定ファイルで使うキーから入力方式を取得する。
    ///
    /// 引数:
    /// * `key`: 設定ファイルの値
    ///
    /// 戻り値:
    /// * `Option<InputStyle>`: 対応する入力方式。存在しない場合は None
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "romaji" => Some(Self::Romaji),
            "kana" => Some(Self::Kana),
            _ => None,
        }
    }

    /// 設定ファイルへ書き出すキー表現を取得する。
    ///
    /// 戻り値:
    /// * `&'static str`: キー表現
    fn to_key(self) -> &'static str {
        match self {
            Self::Romaji => "romaji",
            Self::Kana => "kana",
        }
    }
}

/// かな入力のキーボード配列
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KanaLayout {
    #[default]
    Jis, // JIS配列
    Us, // US配列
}

impl KanaLayout {
    /// かな配列の表示名を取得する。
    ///
    /// 戻り値:
    /// * `&'static str`: かな配列の表示名
    pub fn label(self) -> &'static str {
        match self {
            Self::Jis => "JIS配列",
            Self::Us => "US配列",
        }
    }

    /// 設定ファイルで使うキーからかな配列を取得する。
    ///
    /// 引数:
    /// * `key`: 設定ファイルの値
    ///
    /// 戻り値:
    /// * `Option<KanaLayout>`: 対応するかな配列。存在しない場合は None
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "jis" => Some(Self::Jis),
            "us" => Some(Self::Us),
            _ => None,
        }
    }

    /// 設定ファイルへ書き出すキー表現を取得する。
    ///
    /// 戻り値:
    /// * `&'static str`: キー表現
    fn to_key(self) -> &'static str {
        match self {
            Self::Jis => "jis",
            Self::Us => "us",
        }
    }
}

/// IMEの設定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImeSettings {
    pub input_style: InputStyle,       // 入力方式（ローマ字入力 / かな入力）
    pub kana_layout: KanaLayout,       // かな入力のキーボード配列
    pub live_conversion_enabled: bool, // ライブ変換を有効にするかどうか
    pub prediction_enabled: bool,      // 予測入力を有効にするかどうか
    pub learning_enabled: bool,        // 学習を有効にするかどうか
    pub suppress_learning_for_sensitive_input: bool, // パスワード等の機密入力では学習を抑制するかどうか
    pub debug_logging_enabled: bool,                 // デバッグログを出力するかどうか
}

impl Default for ImeSettings {
    /// 既定値で設定を生成する。
    ///
    /// 戻り値:
    /// * `Self`: 既定値の設定
    fn default() -> Self {
        Self {
            input_style: InputStyle::Romaji,
            kana_layout: KanaLayout::Jis,
            live_conversion_enabled: false,
            prediction_enabled: true,
            learning_enabled: true,
            suppress_learning_for_sensitive_input: true,
            debug_logging_enabled: false,
        }
    }
}

impl ImeSettings {
    /// 設定ファイルのパスを取得する。
    ///
    /// 戻り値:
    /// * `Option<PathBuf>`: 設定ファイルのパス。環境変数が存在しない場合は None
    pub fn settings_file_path() -> Option<PathBuf> {
        let base: PathBuf = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))?
            .into();
        Some(base.join("SamoyedIME").join("settings.txt"))
    }

    /// 設定ファイルから設定を読み込む。読み込めない場合は既定値を返す。
    ///
    /// 戻り値:
    /// * `Self`: 読み込んだ設定。失敗した場合は既定値
    pub fn load_or_default() -> Self {
        let Some(path) = Self::settings_file_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    /// 指定されたファイルから設定を読み込む。読み込めない場合は既定値を返す。
    ///
    /// 引数:
    /// * `path`: 設定ファイルのパス
    ///
    /// 戻り値:
    /// * `Self`: 読み込んだ設定。失敗した場合は既定値
    pub fn load_from(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::default(),
        }
    }

    /// 設定ファイルへ設定を保存する。
    ///
    /// 戻り値:
    /// * `io::Result<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = Self::settings_file_path() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "設定ファイルの保存先を取得できません。",
            ));
        };
        self.save_to(&path)
    }

    /// 指定されたファイルへ設定を保存する。
    ///
    /// 引数:
    /// * `path`: 設定ファイルのパス
    ///
    /// 戻り値:
    /// * `io::Result<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, self.to_text())
    }

    /// 設定をテキスト形式へ変換する。
    ///
    /// 戻り値:
    /// * `String`: 設定ファイルへ書き出す文字列
    pub fn to_text(&self) -> String {
        format!(
            "# Samoyed IME settings\nversion=1\ninput_style={}\nkana_layout={}\nlive_conversion={}\nprediction={}\nlearning={}\nsuppress_learning_for_sensitive_input={}\ndebug_logging={}\n",
            self.input_style.to_key(),
            self.kana_layout.to_key(),
            self.live_conversion_enabled,
            self.prediction_enabled,
            self.learning_enabled,
            self.suppress_learning_for_sensitive_input,
            self.debug_logging_enabled,
        )
    }

    /// テキスト形式から設定を復元する。未知の項目や不正な値は既定値として扱う。
    ///
    /// 引数:
    /// * `text`: 設定ファイルの内容
    ///
    /// 戻り値:
    /// * `Self`: 復元した設定
    pub fn from_text(text: &str) -> Self {
        let mut settings = Self::default();

        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());

            match key {
                "input_style" => {
                    if let Some(style) = InputStyle::from_key(value) {
                        settings.input_style = style;
                    }
                }
                "kana_layout" => {
                    if let Some(layout) = KanaLayout::from_key(value) {
                        settings.kana_layout = layout;
                    }
                }
                "live_conversion" => settings.live_conversion_enabled = parse_bool(value),
                "prediction" => settings.prediction_enabled = parse_bool(value),
                "learning" => settings.learning_enabled = parse_bool(value),
                "suppress_learning_for_sensitive_input" => {
                    settings.suppress_learning_for_sensitive_input = parse_bool(value)
                }
                "debug_logging" => settings.debug_logging_enabled = parse_bool(value),
                _ => {}
            }
        }

        settings
    }
}

/// 設定ファイルの真偽値の文字列を変換する。
///
/// 引数:
/// * `value`: 真偽値の文字列
///
/// 戻り値:
/// * `bool`: `true` の場合は true、それ以外は false
fn parse_bool(value: &str) -> bool {
    value == "true"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_use_romaji_input() {
        let settings = ImeSettings::default();

        assert_eq!(settings.input_style, InputStyle::Romaji);
        assert_eq!(settings.kana_layout, KanaLayout::Jis);
        assert!(!settings.live_conversion_enabled);
        assert!(settings.prediction_enabled);
        assert!(settings.learning_enabled);
        assert!(settings.suppress_learning_for_sensitive_input);
        assert!(!settings.debug_logging_enabled);
    }

    #[test]
    fn settings_round_trip_through_text() {
        let settings = ImeSettings {
            input_style: InputStyle::Kana,
            kana_layout: KanaLayout::Jis,
            live_conversion_enabled: true,
            prediction_enabled: false,
            learning_enabled: false,
            suppress_learning_for_sensitive_input: false,
            debug_logging_enabled: true,
        };

        assert_eq!(ImeSettings::from_text(&settings.to_text()), settings);
    }

    #[test]
    fn from_text_ignores_unknown_and_invalid_values() {
        let settings = ImeSettings::from_text(
            "unknown=value\ninput_style=kana\nprediction=invalid\nlearning=false\n",
        );

        assert_eq!(settings.input_style, InputStyle::Kana);
        assert!(!settings.prediction_enabled);
        assert!(!settings.learning_enabled);
        assert!(settings.suppress_learning_for_sensitive_input);
    }

    #[test]
    fn input_style_keys_and_labels_are_stable() {
        assert_eq!(InputStyle::Romaji.label(), "ローマ字入力");
        assert_eq!(InputStyle::Kana.label(), "かな入力");
        assert_eq!(InputStyle::from_key("romaji"), Some(InputStyle::Romaji));
        assert_eq!(InputStyle::from_key("kana"), Some(InputStyle::Kana));
        assert_eq!(InputStyle::from_key("unknown"), None);
        assert_eq!(KanaLayout::Jis.label(), "JIS配列");
        assert_eq!(KanaLayout::from_key("jis"), Some(KanaLayout::Jis));
        assert_eq!(KanaLayout::Us.label(), "US配列");
        assert_eq!(KanaLayout::from_key("us"), Some(KanaLayout::Us));
        assert_eq!(KanaLayout::from_key("unknown"), None);
    }
}
