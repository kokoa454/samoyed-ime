use crate::connection_costs::ConnectionCostProvider;
use crate::dictionary::{DictEntry, Dictionary};
use crate::part_of_speech::PartOfSpeech;
use std::collections::{HashMap, HashSet};

/// かな漢字変換の候補
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KanjiCandidate {
    pub surface: String,      // 表層形
    pub left_id: u16,         // 左ID
    pub right_id: u16,        // 右ID
    pub word_cost: i32,       // 単語コスト
    pub contextual_cost: i64, // 文脈コスト
    pub(crate) part_of_speech: PartOfSpeech,
}

/// Viterbi経路上の1辞書項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionSegment {
    pub reading: String,                 // 読み
    pub start: usize,                    // 開始位置
    pub end: usize,                      // 終了位置
    pub candidates: Vec<KanjiCandidate>, // 変換候補
    pub selected_index: usize,           // 選択中の候補インデックス
}

impl ConversionSegment {
    /// 選択中の候補を取得する。
    ///
    /// 戻り値:
    /// * `Some(&KanjiCandidate)`: 選択中の候補
    /// * `None`: 選択中の候補が存在しない
    pub fn selected_candidate(&self) -> Option<&KanjiCandidate> {
        self.candidates.get(self.selected_index)
    }
}

/// かな漢字変換の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KanjiConversionResult {
    pub reading: String,                  // 読み
    pub segments: Vec<ConversionSegment>, // 辞書項目
    pub total_cost: i64,                  // 累積コスト
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BunsetsuRange {
    pub(crate) start: usize, // 開始位置
    pub(crate) end: usize,   // 終了位置
    pub(crate) head: usize,  // 文節の代表位置
}

impl KanjiConversionResult {
    /// 各文節の選択中候補を連結した文字列を取得する。
    ///
    /// 戻り値:
    /// * `String`: 各文節の選択中候補を連結した文字列
    pub fn surface(&self) -> String {
        let mut output = String::new();

        for segment in &self.segments {
            if let Some(candidate) = segment.selected_candidate() {
                output.push_str(&candidate.surface);
            }
        }

        output
    }

    /// 文節の範囲を取得する。
    ///
    /// 戻り値:
    /// * `Vec<BunsetsuRange>`: 文節の範囲
    pub(crate) fn bunsetsu_ranges(&self) -> Vec<BunsetsuRange> {
        let mut ranges = Vec::new();
        let mut current_start = 0;
        let mut current_head = None;

        for (index, segment) in self.segments.iter().enumerate() {
            let part_of_speech = segment
                .selected_candidate()
                .map(|candidate| candidate.part_of_speech)
                .unwrap_or(PartOfSpeech::Other);

            match part_of_speech {
                PartOfSpeech::Prefix => {
                    if current_head.is_some() && current_start < index {
                        ranges.push(BunsetsuRange {
                            start: current_start,
                            end: index,
                            head: current_head.take().unwrap(),
                        });
                        current_start = index;
                    }
                }
                PartOfSpeech::Symbol => {
                    if current_start < index {
                        ranges.push(BunsetsuRange {
                            start: current_start,
                            end: index,
                            head: current_head.unwrap_or(current_start),
                        });
                    }

                    ranges.push(BunsetsuRange {
                        start: index,
                        end: index + 1,
                        head: index,
                    });
                    current_start = index + 1;
                    current_head = None;
                }
                PartOfSpeech::Particle
                | PartOfSpeech::Auxiliary
                | PartOfSpeech::Suffix
                | PartOfSpeech::NonIndependent => {
                    if current_head.is_none() {
                        current_head = Some(index);
                    }
                }
                _ => {
                    if let Some(head) = current_head {
                        if current_start < index {
                            ranges.push(BunsetsuRange {
                                start: current_start,
                                end: index,
                                head,
                            });
                            current_start = index;
                        }
                    }
                    current_head = Some(index);
                }
            }
        }

        if current_start < self.segments.len() {
            ranges.push(BunsetsuRange {
                start: current_start,
                end: self.segments.len(),
                head: current_head.unwrap_or(current_start),
            });
        }

        ranges
    }
}

/// かな漢字変換のエラー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KanjiConversionError {
    NoPath, // 辞書経路不明
}

/// ラティス上の単語候補
#[derive(Debug, Clone)]
struct LatticeNode {
    start: usize,                  // 開始位置（文字数）
    end: usize,                    // 終了位置（文字数）
    reading: String,               // 読み
    entry: DictEntry,              // 辞書エントリ
    best_prefix_cost: Option<i64>, // 文頭からこの候補までの最小コスト
    previous: Option<usize>,       // 最小コスト経路で直前に選ばれた候補のインデックス
    best_suffix_cost: Option<i64>, // この候補の後ろから文末までの最小コスト
}

/// ラティス上の候補に到達する経路
#[derive(Debug, Clone, Copy)]
struct PrefixPathState {
    cost: i64,                        // 文頭から現在の候補までの累積コスト
    previous: Option<(usize, usize)>, // 直前のノードと、そのノードの経路順位
}

/// かな漢字変換器
pub struct KanjiConverter<'a, C> {
    dictionary: &'a Dictionary, // 辞書
    connection_costs: &'a C,    // 连接コスト
}

impl<'a, C: ConnectionCostProvider> KanjiConverter<'a, C> {
    /// コンストラクタ。
    pub fn new(dictionary: &'a Dictionary, connection_costs: &'a C) -> Self {
        Self {
            dictionary,
            connection_costs,
        }
    }

    /// 読みを複数の変換経路へ変換する。
    ///
    /// 引数:
    /// * `reading`: 変換する文字列
    /// * `limit`: 取得する変換経路の最大数
    ///
    /// 戻り値:
    /// * `Ok(Vec<KanjiConversionResult>)`: コスト順の変換結果
    /// * `Err(KanjiConversionError::NoPath)`: 完全な変換経路が存在しない
    pub fn convert_nbest(
        &self,
        reading: &str,
        limit: usize,
    ) -> Result<Vec<KanjiConversionResult>, KanjiConversionError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        if reading.is_empty() {
            return Ok(vec![KanjiConversionResult {
                reading: String::new(),
                segments: Vec::new(),
                total_cost: 0,
            }]);
        }

        match self.convert_nbest_contiguous(reading, limit) {
            Ok(results) if !results.is_empty() => Ok(results),

            Ok(_) | Err(KanjiConversionError::NoPath) => {
                let result = self.convert_with_passthrough(reading)?;
                Ok(vec![result])
            }
        }
    }

    /// 連続する数字の文節を1つに統合する。
    ///
    /// 引数:
    /// * `segments`: 文節のベクタ
    ///
    /// 戻り値:
    /// * `Result<Vec<ConversionSegment>, KanjiConversionError>`: 統合された文節のベクタ
    fn merge_consecutive_numeric_segments(
        &self,
        segments: Vec<ConversionSegment>,
    ) -> Result<Vec<ConversionSegment>, KanjiConversionError> {
        let mut merged = Vec::with_capacity(segments.len());
        let mut index = 0;

        while index < segments.len() {
            let segment = &segments[index];

            let is_numeric = !segment.reading.is_empty()
                && segment.reading.chars().all(|ch| ch.is_ascii_digit());

            // 数字以外はそのまま残す
            if !is_numeric {
                merged.push(segment.clone());
                index += 1;
                continue;
            }

            // 連続する数字の範囲を探す
            let group_start = index;
            index += 1;

            while index < segments.len() {
                let previous = &segments[index - 1];
                let current = &segments[index];

                let current_is_numeric = !current.reading.is_empty()
                    && current.reading.chars().all(|ch| ch.is_ascii_digit());

                if !current_is_numeric || previous.end != current.start {
                    break;
                }

                index += 1;
            }

            let group = &segments[group_start..index];

            // 1桁だけなら統合しない
            if group.len() == 1 {
                merged.push(group[0].clone());
                continue;
            }

            let first_candidate = group[0]
                .selected_candidate()
                .ok_or(KanjiConversionError::NoPath)?;

            let last_candidate = group
                .last()
                .and_then(|segment| segment.selected_candidate())
                .ok_or(KanjiConversionError::NoPath)?;

            // 各桁の単語コストと、数字間の接続コストを合算
            let mut combined_word_cost = 0_i64;

            for (i, segment) in group.iter().enumerate() {
                let candidate = segment
                    .selected_candidate()
                    .ok_or(KanjiConversionError::NoPath)?;

                if i > 0 {
                    let previous_candidate = group[i - 1]
                        .selected_candidate()
                        .ok_or(KanjiConversionError::NoPath)?;

                    let connection_cost = self
                        .connection_costs
                        .transition_cost(previous_candidate.right_id, candidate.left_id)
                        .ok_or(KanjiConversionError::NoPath)?;

                    combined_word_cost = combined_word_cost
                        .checked_add(i64::from(connection_cost))
                        .ok_or(KanjiConversionError::NoPath)?;
                }

                combined_word_cost = combined_word_cost
                    .checked_add(i64::from(candidate.word_cost))
                    .ok_or(KanjiConversionError::NoPath)?;
            }

            let combined_word_cost =
                i32::try_from(combined_word_cost).map_err(|_| KanjiConversionError::NoPath)?;

            // 元の数字をそのまま維持
            let reading: String = group
                .iter()
                .map(|segment| segment.reading.as_str())
                .collect();

            let candidate = KanjiCandidate {
                surface: reading.clone(),
                left_id: first_candidate.left_id,
                right_id: last_candidate.right_id,
                word_cost: combined_word_cost,
                contextual_cost: first_candidate.contextual_cost,
                part_of_speech: first_candidate.part_of_speech,
            };

            merged.push(ConversionSegment {
                reading,
                start: group[0].start,
                end: group[group.len() - 1].end,
                candidates: vec![candidate],
                selected_index: 0,
            });
        }

        Ok(merged)
    }

    /// 読みをかな漢字変換する（文節区切りなし）。
    ///
    /// 引数
    /// * `reading`: 変換する文字列
    ///
    /// 戻り値
    /// * `KanjiConversionResult`: 変換結果
    /// * `KanjiConversionError::NoPath`: 変換結果が存在しない
    fn convert_contiguous(
        &self,
        reading: &str,
    ) -> Result<KanjiConversionResult, KanjiConversionError> {
        if reading.is_empty() {
            return Ok(KanjiConversionResult {
                reading: String::new(),
                segments: Vec::new(),
                total_cost: 0,
            });
        }

        // 文字位置とUTF-8バイト位置の対応を作る
        let byte_offsets: Vec<usize> = reading
            .char_indices()
            .map(|(byte_index, _)| byte_index)
            .chain(std::iter::once(reading.len()))
            .collect();

        let char_count = byte_offsets.len() - 1;

        // 各候補をラティスのノードとして登録する
        let mut nodes = Vec::<LatticeNode>::new();
        let mut nodes_by_start = vec![Vec::<usize>::new(); char_count + 1];
        let mut nodes_by_end = vec![Vec::<usize>::new(); char_count + 1];

        for start in 0..char_count {
            let suffix = &reading[byte_offsets[start]..];

            for prefix_match in self.dictionary.common_prefix_search(suffix) {
                let matched_length = prefix_match.reading.chars().count();

                if matched_length == 0 {
                    continue;
                }

                let end = start + matched_length;

                if end > char_count {
                    continue;
                }

                for entry in prefix_match.candidates {
                    let node_index = nodes.len();

                    nodes.push(LatticeNode {
                        start,
                        end,
                        reading: prefix_match.reading.to_string(),
                        entry: entry.clone(),
                        best_prefix_cost: None,
                        previous: None,
                        best_suffix_cost: None,
                    });

                    nodes_by_start[start].push(node_index);
                    nodes_by_end[end].push(node_index);
                }
            }
        }

        if nodes.is_empty() {
            return Err(KanjiConversionError::NoPath);
        }

        // 前向きViterbi探索
        // 各候補について、そこまでの最小累積コストを計算する
        // 単語の生起コストと、直前の単語からの連接コストを加算する
        for start in 0..char_count {
            for &node_index in &nodes_by_start[start] {
                let left_id = nodes[node_index].entry.left_id;
                let word_cost = i64::from(nodes[node_index].entry.cost);

                let mut best_cost: Option<i64> = None;
                let mut best_previous: Option<usize> = None;

                if start == 0 {
                    if let Some(start_cost) = self.connection_costs.start_cost(left_id) {
                        best_cost = i64::from(start_cost).checked_add(word_cost);
                    }
                } else {
                    for &previous_index in &nodes_by_end[start] {
                        let Some(previous_cost) = nodes[previous_index].best_prefix_cost else {
                            continue;
                        };

                        let previous_right_id = nodes[previous_index].entry.right_id;

                        let Some(connection_cost) = self
                            .connection_costs
                            .transition_cost(previous_right_id, left_id)
                        else {
                            continue;
                        };

                        let Some(candidate_cost) = previous_cost
                            .checked_add(i64::from(connection_cost))
                            .and_then(|cost| cost.checked_add(word_cost))
                        else {
                            continue;
                        };

                        if best_cost.map_or(true, |cost| candidate_cost < cost) {
                            best_cost = Some(candidate_cost);
                            best_previous = Some(previous_index);
                        }
                    }
                }

                nodes[node_index].best_prefix_cost = best_cost;
                nodes[node_index].previous = best_previous;
            }
        }

        // 後ろ向きの最小コスト計算
        // 各候補から文末までの最小コストを計算する
        // この情報は、同じ文節範囲にある候補の文脈込みランキングに使う
        for start in (0..char_count).rev() {
            for &node_index in &nodes_by_start[start] {
                let end = nodes[node_index].end;
                let right_id = nodes[node_index].entry.right_id;

                let mut best_cost: Option<i64> = None;

                if end == char_count {
                    best_cost = self.connection_costs.end_cost(right_id).map(i64::from);
                } else {
                    for &next_index in &nodes_by_start[end] {
                        let Some(suffix_cost) = nodes[next_index].best_suffix_cost else {
                            continue;
                        };

                        let next_left_id = nodes[next_index].entry.left_id;
                        let next_word_cost = i64::from(nodes[next_index].entry.cost);

                        let Some(connection_cost) = self
                            .connection_costs
                            .transition_cost(right_id, next_left_id)
                        else {
                            continue;
                        };

                        let Some(candidate_cost) = i64::from(connection_cost)
                            .checked_add(next_word_cost)
                            .and_then(|cost| cost.checked_add(suffix_cost))
                        else {
                            continue;
                        };

                        if best_cost.map_or(true, |cost| candidate_cost < cost) {
                            best_cost = Some(candidate_cost);
                        }
                    }
                }

                nodes[node_index].best_suffix_cost = best_cost;
            }
        }

        // 文末まで到達できる最良経路を選択する
        let mut best_final: Option<(usize, i64)> = None;

        for &node_index in &nodes_by_end[char_count] {
            let (Some(prefix_cost), Some(suffix_cost)) = (
                nodes[node_index].best_prefix_cost,
                nodes[node_index].best_suffix_cost,
            ) else {
                continue;
            };

            let Some(total_cost) = prefix_cost.checked_add(suffix_cost) else {
                continue;
            };

            if best_final.map_or(true, |(_, cost)| total_cost < cost) {
                best_final = Some((node_index, total_cost));
            }
        }

        let Some((best_end, total_cost)) = best_final else {
            return Err(KanjiConversionError::NoPath);
        };

        // 最良経路を逆向きにたどり、文節列を復元する
        let mut path = Vec::new();
        let mut current = best_end;

        loop {
            path.push(current);

            let Some(previous) = nodes[current].previous else {
                break;
            };

            current = previous;
        }

        path.reverse();

        // 選択経路の各文節について、同じ読み範囲の候補を集める
        // best_prefix_cost + best_suffix_costで、候補を含む経路の最小コストを計算し、文脈を考慮した候補順位を付ける
        let mut segments = Vec::with_capacity(path.len());

        for &selected_node_index in &path {
            let selected_node = &nodes[selected_node_index];
            let start = selected_node.start;
            let end = selected_node.end;

            let mut candidates: Vec<(usize, KanjiCandidate)> = Vec::new();

            for &candidate_node_index in &nodes_by_start[start] {
                let candidate_node = &nodes[candidate_node_index];

                if candidate_node.end != end {
                    continue;
                }

                let (Some(prefix_cost), Some(suffix_cost)) = (
                    candidate_node.best_prefix_cost,
                    candidate_node.best_suffix_cost,
                ) else {
                    continue;
                };

                let Some(contextual_cost) = prefix_cost.checked_add(suffix_cost) else {
                    continue;
                };

                candidates.push((
                    candidate_node_index,
                    KanjiCandidate {
                        surface: candidate_node.entry.surface.clone(),
                        left_id: candidate_node.entry.left_id,
                        right_id: candidate_node.entry.right_id,
                        word_cost: candidate_node.entry.cost,
                        contextual_cost,
                        part_of_speech: candidate_node.entry.part_of_speech,
                    },
                ));
            }

            candidates.sort_by(|(left_index, left), (right_index, right)| {
                left.contextual_cost
                    .cmp(&right.contextual_cost)
                    .then_with(|| left.word_cost.cmp(&right.word_cost))
                    .then_with(|| left.surface.cmp(&right.surface))
                    .then_with(|| left_index.cmp(right_index))
            });

            let selected_index = candidates
                .iter()
                .position(|(node_index, _)| *node_index == selected_node_index)
                .ok_or(KanjiConversionError::NoPath)?;

            segments.push(ConversionSegment {
                reading: selected_node.reading.clone(),
                start,
                end,
                candidates: candidates
                    .into_iter()
                    .map(|(_, candidate)| candidate)
                    .collect(),
                selected_index,
            });
        }

        let segments = self.merge_consecutive_numeric_segments(segments)?;

        Ok(KanjiConversionResult {
            reading: reading.to_string(),
            segments,
            total_cost,
        })
    }

    /// 読みを複数の文節分割経路へ変換する。
    /// 各ラティスノードについて上位limit個の経路を保持する。
    ///
    /// 引数:
    /// * `reading`: 変換する文字列
    /// * `limit`: 取得する変換経路の最大数
    ///
    /// 戻り値:
    /// * `Ok(Vec<KanjiConversionResult>)`: コスト順の変換結果
    /// * `Err(KanjiConversionError::NoPath)`: 完全な経路が存在しない
    fn convert_nbest_contiguous(
        &self,
        reading: &str,
        limit: usize,
    ) -> Result<Vec<KanjiConversionResult>, KanjiConversionError> {
        if reading.is_empty() {
            return Ok(vec![KanjiConversionResult {
                reading: String::new(),
                segments: Vec::new(),
                total_cost: 0,
            }]);
        }

        if limit == 0 {
            return Ok(Vec::new());
        }

        // 文字位置とUTF-8バイト位置の対応を作る
        let byte_offsets: Vec<usize> = reading
            .char_indices()
            .map(|(byte_index, _)| byte_index)
            .chain(std::iter::once(reading.len()))
            .collect();

        let char_count = byte_offsets.len() - 1;

        // 各候補をラティスのノードとして登録する
        let mut nodes = Vec::<LatticeNode>::new();
        let mut nodes_by_start = vec![Vec::<usize>::new(); char_count + 1];
        let mut nodes_by_end = vec![Vec::<usize>::new(); char_count + 1];

        for start in 0..char_count {
            let suffix = &reading[byte_offsets[start]..];

            for prefix_match in self.dictionary.common_prefix_search(suffix) {
                let matched_length = prefix_match.reading.chars().count();

                if matched_length == 0 {
                    continue;
                }

                let end = start + matched_length;

                if end > char_count {
                    continue;
                }

                for entry in prefix_match.candidates {
                    let node_index = nodes.len();

                    nodes.push(LatticeNode {
                        start,
                        end,
                        reading: prefix_match.reading.to_string(),
                        entry: entry.clone(),
                        best_prefix_cost: None,
                        previous: None,
                        best_suffix_cost: None,
                    });

                    nodes_by_start[start].push(node_index);
                    nodes_by_end[end].push(node_index);
                }
            }
        }

        if nodes.is_empty() {
            return Err(KanjiConversionError::NoPath);
        }

        // 各ノードに到達する上位limit個の経路を保持する
        let mut prefix_paths = vec![Vec::<PrefixPathState>::new(); nodes.len()];

        // 前向きN-best Viterbi探索
        for start in 0..char_count {
            for &node_index in &nodes_by_start[start] {
                let left_id = nodes[node_index].entry.left_id;
                let word_cost = i64::from(nodes[node_index].entry.cost);

                let mut paths = Vec::<PrefixPathState>::new();

                if start == 0 {
                    // 文頭からの接続
                    if let Some(start_cost) = self.connection_costs.start_cost(left_id) {
                        if let Some(cost) = i64::from(start_cost).checked_add(word_cost) {
                            paths.push(PrefixPathState {
                                cost,
                                previous: None,
                            });
                        }
                    }
                } else {
                    // 直前の位置で終了する全候補から経路を引き継ぐ
                    for &previous_index in &nodes_by_end[start] {
                        let previous_right_id = nodes[previous_index].entry.right_id;

                        let Some(connection_cost) = self
                            .connection_costs
                            .transition_cost(previous_right_id, left_id)
                        else {
                            continue;
                        };

                        // 直前の候補が保持する上位経路をすべて評価する
                        for (previous_rank, previous_path) in
                            prefix_paths[previous_index].iter().enumerate()
                        {
                            let Some(cost) = previous_path
                                .cost
                                .checked_add(i64::from(connection_cost))
                                .and_then(|value| value.checked_add(word_cost))
                            else {
                                continue;
                            };

                            paths.push(PrefixPathState {
                                cost,
                                previous: Some((previous_index, previous_rank)),
                            });
                        }
                    }
                }

                // 累積コストが小さい経路を優先する
                // 同点の場合は直前のノードと経路順位で順序を固定する
                paths.sort_by(|left, right| {
                    left.cost
                        .cmp(&right.cost)
                        .then_with(|| left.previous.cmp(&right.previous))
                });

                // 各ノードにつき上位limit個だけ保持する
                paths.truncate(limit);

                // 既存の候補ランキング処理でも利用するため、最良経路のコストをLatticeNodeへ保存する
                nodes[node_index].best_prefix_cost = paths.first().map(|path| path.cost);

                nodes[node_index].previous = paths
                    .first()
                    .and_then(|path| path.previous.map(|(index, _)| index));

                prefix_paths[node_index] = paths;
            }
        }

        // 後ろ向きの最小コスト計算
        // 既存の候補ランキング処理と同じ計算を行う
        for start in (0..char_count).rev() {
            for &node_index in &nodes_by_start[start] {
                let end = nodes[node_index].end;
                let right_id = nodes[node_index].entry.right_id;

                let mut best_cost: Option<i64> = None;

                if end == char_count {
                    best_cost = self.connection_costs.end_cost(right_id).map(i64::from);
                } else {
                    for &next_index in &nodes_by_start[end] {
                        let Some(suffix_cost) = nodes[next_index].best_suffix_cost else {
                            continue;
                        };

                        let next_left_id = nodes[next_index].entry.left_id;
                        let next_word_cost = i64::from(nodes[next_index].entry.cost);

                        let Some(connection_cost) = self
                            .connection_costs
                            .transition_cost(right_id, next_left_id)
                        else {
                            continue;
                        };

                        let Some(candidate_cost) = i64::from(connection_cost)
                            .checked_add(next_word_cost)
                            .and_then(|cost| cost.checked_add(suffix_cost))
                        else {
                            continue;
                        };

                        if best_cost.map_or(true, |cost| candidate_cost < cost) {
                            best_cost = Some(candidate_cost);
                        }
                    }
                }

                nodes[node_index].best_suffix_cost = best_cost;
            }
        }

        // 文末まで到達できるすべての経路を集める
        // (総コスト, 最終ノード, 最終ノード内の経路順位)
        let mut final_paths = Vec::<(i64, usize, usize)>::new();

        for &node_index in &nodes_by_end[char_count] {
            let Some(end_cost) = self
                .connection_costs
                .end_cost(nodes[node_index].entry.right_id)
                .map(i64::from)
            else {
                continue;
            };

            for (rank, prefix_path) in prefix_paths[node_index].iter().enumerate() {
                let Some(total_cost) = prefix_path.cost.checked_add(end_cost) else {
                    continue;
                };

                final_paths.push((total_cost, node_index, rank));
            }
        }

        // 総コストの小さい経路から処理する
        final_paths.sort_by_key(|&(cost, node_index, rank)| (cost, node_index, rank));

        if final_paths.is_empty() {
            return Err(KanjiConversionError::NoPath);
        }

        let mut results = Vec::<KanjiConversionResult>::new();

        // 最終的な変換結果が重複しないようにする
        let mut seen_paths = HashSet::<Vec<(usize, usize, String, String)>>::new();

        for (total_cost, final_node, final_rank) in final_paths {
            // (ノード番号, そのノード内の経路順位) を使って経路を復元
            let mut path = Vec::<usize>::new();
            let mut current = (final_node, final_rank);

            loop {
                path.push(current.0);

                let previous = prefix_paths
                    .get(current.0)
                    .and_then(|paths| paths.get(current.1))
                    .ok_or(KanjiConversionError::NoPath)?
                    .previous;

                match previous {
                    Some(previous_state) => {
                        current = previous_state;
                    }
                    None => break,
                }
            }

            path.reverse();

            // 復元した経路から文節列を生成する
            let mut segments = Vec::with_capacity(path.len());

            for &selected_node_index in &path {
                let selected_node = &nodes[selected_node_index];
                let start = selected_node.start;
                let end = selected_node.end;

                let mut candidates: Vec<(usize, KanjiCandidate)> = Vec::new();

                // 同じ読み範囲にある候補を収集する
                for &candidate_node_index in &nodes_by_start[start] {
                    let candidate_node = &nodes[candidate_node_index];

                    if candidate_node.end != end {
                        continue;
                    }

                    let (Some(prefix_cost), Some(suffix_cost)) = (
                        candidate_node.best_prefix_cost,
                        candidate_node.best_suffix_cost,
                    ) else {
                        continue;
                    };

                    let Some(contextual_cost) = prefix_cost.checked_add(suffix_cost) else {
                        continue;
                    };

                    candidates.push((
                        candidate_node_index,
                        KanjiCandidate {
                            surface: candidate_node.entry.surface.clone(),
                            left_id: candidate_node.entry.left_id,
                            right_id: candidate_node.entry.right_id,
                            word_cost: candidate_node.entry.cost,
                            contextual_cost,
                            part_of_speech: candidate_node.entry.part_of_speech,
                        },
                    ));
                }

                // 文脈を考慮したコスト順に候補を並べる
                candidates.sort_by(|(left_index, left), (right_index, right)| {
                    left.contextual_cost
                        .cmp(&right.contextual_cost)
                        .then_with(|| left.word_cost.cmp(&right.word_cost))
                        .then_with(|| left.surface.cmp(&right.surface))
                        .then_with(|| left_index.cmp(right_index))
                });

                // この経路で選択された候補の位置を取得する
                let selected_index = candidates
                    .iter()
                    .position(|(node_index, _)| *node_index == selected_node_index)
                    .ok_or(KanjiConversionError::NoPath)?;

                segments.push(ConversionSegment {
                    reading: selected_node.reading.clone(),
                    start,
                    end,
                    candidates: candidates
                        .into_iter()
                        .map(|(_, candidate)| candidate)
                        .collect(),
                    selected_index,
                });
            }

            // 連続する数字の文節を統合する
            let segments = self.merge_consecutive_numeric_segments(segments)?;

            // 選択候補・文節境界が同じ結果は重複として扱う
            let signature: Vec<(usize, usize, String, String)> = segments
                .iter()
                .map(|segment| {
                    let candidate = segment
                        .selected_candidate()
                        .ok_or(KanjiConversionError::NoPath)?;

                    Ok((
                        segment.start,
                        segment.end,
                        segment.reading.clone(),
                        candidate.surface.clone(),
                    ))
                })
                .collect::<Result<_, KanjiConversionError>>()?;

            if !seen_paths.insert(signature) {
                continue;
            }

            results.push(KanjiConversionResult {
                reading: reading.to_owned(),
                segments,
                total_cost,
            });

            if results.len() >= limit {
                break;
            }
        }

        if results.is_empty() {
            return Err(KanjiConversionError::NoPath);
        }

        Ok(results)
    }

    /// 数字・記号などを保持しながら、文章を部分ごとに変換する。
    ///
    /// 引数:
    /// * `reading`: 変換する文字列
    ///
    /// 戻り値:
    /// * `(KanjiConversionResult, KanjiConversionError)`: 変換結果
    fn convert_with_passthrough(
        &self,
        reading: &str,
    ) -> Result<KanjiConversionResult, KanjiConversionError> {
        if !reading.chars().any(Self::is_passthrough_char) {
            return Err(KanjiConversionError::NoPath);
        }

        // UTF-8バイト位置と文字位置を両方保持する
        // Stringのスライスはバイト位置、文節の範囲は文字位置を使う
        let char_count = reading.chars().count();

        // (保持する部分か, 開始バイト, 終了バイト, 開始文字位置, 終了文字位置)
        let mut chunks: Vec<(bool, usize, usize, usize, usize)> = Vec::new();

        let first_char = reading.chars().next().ok_or(KanjiConversionError::NoPath)?;

        let mut chunk_byte_start = 0;
        let mut chunk_char_start = 0;
        let mut chunk_is_passthrough = Self::is_passthrough_char(first_char);

        for (char_index, (byte_index, ch)) in reading.char_indices().enumerate().skip(1) {
            let is_passthrough = Self::is_passthrough_char(ch);

            if is_passthrough != chunk_is_passthrough {
                chunks.push((
                    chunk_is_passthrough,
                    chunk_byte_start,
                    byte_index,
                    chunk_char_start,
                    char_index,
                ));

                chunk_byte_start = byte_index;
                chunk_char_start = char_index;
                chunk_is_passthrough = is_passthrough;
            }
        }

        chunks.push((
            chunk_is_passthrough,
            chunk_byte_start,
            reading.len(),
            chunk_char_start,
            char_count,
        ));

        let mut segments = Vec::new();
        let mut total_cost = 0_i64;

        for (is_passthrough, byte_start, byte_end, char_start, char_end) in chunks {
            let chunk = &reading[byte_start..byte_end];

            if is_passthrough {
                // 保持する部分も、現在の結果型で出力できるように候補を1つ持つ文節として表現
                // この文節はViterbiの接続計算には参加しない
                segments.push(ConversionSegment {
                    reading: chunk.to_owned(),
                    start: char_start,
                    end: char_end,
                    candidates: vec![KanjiCandidate {
                        surface: chunk.to_owned(),
                        left_id: 0,
                        right_id: 0,
                        word_cost: 0,
                        contextual_cost: 0,
                        part_of_speech: PartOfSpeech::Other,
                    }],
                    selected_index: 0,
                });
            } else {
                // 日本語部分は、既存のViterbi探索を使う
                let mut result = self.convert_contiguous(chunk)?;

                if !Self::has_sufficient_lexical_coverage(chunk, &result) {
                    return Err(KanjiConversionError::NoPath);
                }

                total_cost = total_cost
                    .checked_add(result.total_cost)
                    .ok_or(KanjiConversionError::NoPath)?;

                // 各部分のローカルな範囲を、元の文章の範囲に直す
                for segment in &mut result.segments {
                    segment.start += char_start;
                    segment.end += char_start;
                }

                segments.extend(result.segments);
            }
        }

        Ok(KanjiConversionResult {
            reading: reading.to_owned(),
            segments,
            total_cost,
        })
    }

    /// 通常の辞書変換をせず、そのまま保持する文字を判定する。
    ///
    /// 引数:
    /// * `ch`: 文字
    ///
    /// 戻り値:
    /// * `bool`: `true` なら保持する、`false` なら変換する
    fn is_passthrough_char(ch: char) -> bool {
        ch.is_numeric()
            || ch.is_whitespace()
            || ch.is_ascii_punctuation()
            || matches!(
                ch as u32,
                0x2000..=0x206F
                    | 0x20A0..=0x20CF
                    | 0x2100..=0x214F
                    | 0x2190..=0x21FF
                    | 0x2200..=0x22FF
                    | 0x2300..=0x23FF
                    | 0x2460..=0x24FF
                    | 0x2500..=0x257F
                    | 0x25A0..=0x25FF
                    | 0x2600..=0x27BF
                    | 0x2900..=0x297F
                    | 0x2B00..=0x2BFF
                    | 0x3000..=0x303F
                    | 0xFE10..=0xFE1F
                    | 0xFE30..=0xFE4F
                    | 0xFF01..=0xFF0F
                    | 0xFF1A..=0xFF20
                    | 0xFF3B..=0xFF40
                    | 0xFF5B..=0xFF65
                    | 0x1F000..=0x1FAFF
            )
    }

    /// フォールバック対象の文章に、複数文字の辞書候補が十分に含まれているかを判定する。
    ///
    /// 引数:
    /// * `input`: 元の文章
    /// * `result`: 変換結果
    ///
    /// 戻り値:
    /// * `bool`: `true` なら十分なカバレッジがある、`false` なら不十分
    fn has_sufficient_lexical_coverage(input: &str, result: &KanjiConversionResult) -> bool {
        let chars: Vec<char> = input.chars().collect();
        let total_chars = chars.len();

        // 長い同一文字の繰り返しを、辞書候補があるという理由だけで不自然に変換してしまうことを防ぐ
        if total_chars >= 8 {
            let mut counts = HashMap::<char, usize>::new();

            for ch in &chars {
                *counts.entry(*ch).or_default() += 1;
            }

            let max_count = counts.values().copied().max().unwrap_or(0);

            // 1文字が全体の75%以上を占める場合は拒否する
            if max_count.saturating_mul(4) >= total_chars.saturating_mul(3) {
                return false;
            }
        }

        // 1文字の入力は通常の辞書変換を妨げない
        if total_chars <= 1 {
            return true;
        }

        let multi_char_count: usize = result
            .segments
            .iter()
            .filter(|segment| segment.reading.chars().count() >= 2)
            .map(|segment| segment.reading.chars().count())
            .sum();

        multi_char_count.saturating_mul(2) >= total_chars
    }
}

#[cfg(test)]
mod tests {
    use crate::dictionary::tests::dictionary_from_tsv as create_dictionary;

    use super::*;
    use std::collections::{HashMap, HashSet};

    impl<'a, C: ConnectionCostProvider> KanjiConverter<'a, C> {
        pub(crate) fn convert(
            &self,
            reading: &str,
        ) -> Result<KanjiConversionResult, KanjiConversionError> {
            match self.convert_contiguous(reading) {
                Ok(result) => Ok(result),
                Err(KanjiConversionError::NoPath) => self.convert_with_passthrough(reading),
            }
        }
    }

    /// テスト用の接続コスト。
    /// 実際のMozcの接続コストではない。
    #[derive(Default)]
    struct TestConnectionCosts {
        transitions: HashMap<(u16, u16), i32>,
        start_costs: HashMap<u16, i32>,
        end_costs: HashMap<u16, i32>,
        unavailable_starts: HashSet<u16>,
        unavailable_transitions: HashSet<(u16, u16)>,
        unavailable_ends: HashSet<u16>,
    }

    impl ConnectionCostProvider for TestConnectionCosts {
        fn start_cost(&self, left_id: u16) -> Option<i32> {
            if self.unavailable_starts.contains(&left_id) {
                return None;
            }

            Some(*self.start_costs.get(&left_id).unwrap_or(&0))
        }

        fn transition_cost(&self, previous_right_id: u16, next_left_id: u16) -> Option<i32> {
            let key = (previous_right_id, next_left_id);

            if self.unavailable_transitions.contains(&key) {
                return None;
            }

            Some(*self.transitions.get(&key).unwrap_or(&0))
        }

        fn end_cost(&self, right_id: u16) -> Option<i32> {
            if self.unavailable_ends.contains(&right_id) {
                return None;
            }

            Some(*self.end_costs.get(&right_id).unwrap_or(&0))
        }
    }

    fn score_exact_path<C: ConnectionCostProvider>(
        dictionary: &Dictionary,
        connection_costs: &C,
        readings: &[&str],
        surfaces: &[&str],
    ) -> Option<i64> {
        if readings.is_empty() || readings.len() != surfaces.len() {
            return None;
        }

        let entries: Vec<&[DictEntry]> = readings
            .iter()
            .map(|reading| dictionary.lookup(reading))
            .collect();

        // (現在の文節に対応する辞書エントリのインデックス, 累積コスト)
        let mut states = Vec::<(usize, i64)>::new();

        // 最初の文節を初期化する
        for (index, entry) in entries[0].iter().enumerate() {
            if entry.surface != surfaces[0] {
                continue;
            }

            let start_cost = connection_costs.start_cost(entry.left_id)?;

            let cost = i64::from(start_cost).checked_add(i64::from(entry.cost))?;

            states.push((index, cost));
        }

        if states.is_empty() {
            return None;
        }

        // 2番目以降の文節を順番に評価する
        for segment_index in 1..readings.len() {
            let mut next_states = Vec::<(usize, i64)>::new();

            for (current_index, current_entry) in entries[segment_index].iter().enumerate() {
                if current_entry.surface != surfaces[segment_index] {
                    continue;
                }

                let mut best_cost: Option<i64> = None;

                for &(previous_index, previous_cost) in &states {
                    let previous_entry = &entries[segment_index - 1][previous_index];

                    let Some(connection_cost) = connection_costs
                        .transition_cost(previous_entry.right_id, current_entry.left_id)
                    else {
                        continue;
                    };

                    let Some(cost) = previous_cost
                        .checked_add(i64::from(connection_cost))
                        .and_then(|value| value.checked_add(i64::from(current_entry.cost)))
                    else {
                        continue;
                    };

                    if best_cost.map_or(true, |best| cost < best) {
                        best_cost = Some(cost);
                    }
                }

                if let Some(cost) = best_cost {
                    next_states.push((current_index, cost));
                }
            }

            states = next_states;

            if states.is_empty() {
                return None;
            }
        }

        // 文末コストを加算する
        states
            .iter()
            .filter_map(|&(index, cost)| {
                let entry = entries.last()?.get(index)?;

                connection_costs
                    .end_cost(entry.right_id)
                    .and_then(|end_cost| cost.checked_add(i64::from(end_cost)))
            })
            .min()
    }

    #[test]
    fn viterbi_selects_path_using_transition_costs() {
        let dictionary = create_dictionary(
            "あ\t1\t1\t0\t亜\n\
             あい\t2\t2\t100\t愛\n\
             い\t3\t3\t0\t胃\n\
             う\t4\t4\t0\t鵜\n\
             いう\t5\t5\t200\t言う\n",
        );

        let mut costs = TestConnectionCosts::default();

        // 「あ」→「い」の接続を高コストにする。
        costs.transitions.insert((1, 3), 1000);

        let converter = KanjiConverter::new(&dictionary, &costs);
        let result = converter.convert("あいう").unwrap();

        let readings: Vec<&str> = result
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        assert_eq!(readings, vec!["あい", "う"]);
        assert_eq!(result.surface(), "愛鵜");
        assert_eq!(result.total_cost, 100);
    }

    #[test]
    fn candidate_ranking_uses_surrounding_context() {
        let dictionary = create_dictionary(
            "あい\t2\t2\t10\t優\n\
             あい\t6\t6\t0\t安\n\
             う\t4\t4\t0\t兎\n",
        );

        let mut costs = TestConnectionCosts::default();

        // 「安」は単語コストが低いが、後ろの「兎」との接続を高くする。
        costs.transitions.insert((6, 4), 100);

        let converter = KanjiConverter::new(&dictionary, &costs);
        let result = converter.convert("あいう").unwrap();

        let first_segment = &result.segments[0];

        assert_eq!(first_segment.reading, "あい");
        assert_eq!(first_segment.selected_candidate().unwrap().surface, "優");

        let better_context_cost = first_segment
            .candidates
            .iter()
            .find(|candidate| candidate.surface == "優")
            .unwrap()
            .contextual_cost;

        let worse_context_cost = first_segment
            .candidates
            .iter()
            .find(|candidate| candidate.surface == "安")
            .unwrap()
            .contextual_cost;

        assert!(better_context_cost < worse_context_cost);
    }

    #[test]
    fn conversion_fails_when_no_complete_path_exists() {
        let dictionary = create_dictionary("あ\t1\t1\t0\t亜\n");
        let costs = TestConnectionCosts::default();

        let converter = KanjiConverter::new(&dictionary, &costs);

        assert_eq!(converter.convert("あい"), Err(KanjiConversionError::NoPath));
    }

    #[test]
    fn empty_reading_returns_empty_result() {
        let dictionary = create_dictionary("");
        let costs = TestConnectionCosts::default();

        let converter = KanjiConverter::new(&dictionary, &costs);
        let result = converter.convert("").unwrap();

        assert!(result.segments.is_empty());
        assert_eq!(result.surface(), "");
        assert_eq!(result.total_cost, 0);
    }

    #[test]
    fn converts_with_embedded_mozc_dictionary_and_connection_costs() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let result = converter
            .convert("にほんご")
            .expect("にほんご should have a complete conversion path");

        // 入力した読みが変換結果に保持されている。
        assert_eq!(result.reading, "にほんご");

        // 実際のMozc辞書から「日本語」を選択できることを確認する。
        assert_eq!(result.surface(), "日本語");

        // 文節の読みを連結すると、入力した読みと一致する。
        let joined_reading: String = result
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        assert_eq!(joined_reading, "にほんご");

        // 文節の開始・終了位置が連続していることを確認する。
        assert_eq!(
            result.segments.first().map(|segment| segment.start),
            Some(0)
        );

        assert_eq!(
            result.segments.last().map(|segment| segment.end),
            Some("にほんご".chars().count())
        );

        for pair in result.segments.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }

        // 選択された候補から総コストを再計算する。
        let selected_candidates: Vec<&KanjiCandidate> = result
            .segments
            .iter()
            .map(|segment| {
                segment
                    .selected_candidate()
                    .expect("each segment must have a selected candidate")
            })
            .collect();

        let first = selected_candidates
            .first()
            .expect("conversion result must contain at least one segment");

        let mut recomputed_cost = i64::from(connection_costs.start_cost(first.left_id).unwrap());

        recomputed_cost += i64::from(first.word_cost);

        for pair in selected_candidates.windows(2) {
            let previous = pair[0];
            let next = pair[1];

            let transition_cost = connection_costs
                .transition_cost(previous.right_id, next.left_id)
                .expect("selected path must have valid transitions");

            recomputed_cost += i64::from(transition_cost);
            recomputed_cost += i64::from(next.word_cost);
        }

        let last = selected_candidates
            .last()
            .expect("conversion result must contain at least one segment");

        recomputed_cost += i64::from(
            connection_costs
                .end_cost(last.right_id)
                .expect("selected path must have a valid end connection"),
        );

        assert_eq!(
            result.total_cost, recomputed_cost,
            "reported total cost must match the selected segment path"
        );
    }

    #[test]
    fn start_cost_affects_selected_candidate() {
        let dictionary = create_dictionary(
            "あ\t1\t1\t0\t文頭コスト大\n\
             あ\t2\t2\t0\t文頭コスト小\n",
        );

        let mut costs = TestConnectionCosts::default();

        costs.start_costs.insert(1, 100);

        let converter = KanjiConverter::new(&dictionary, &costs);
        let result = converter.convert("あ").unwrap();

        assert_eq!(result.surface(), "文頭コスト小");
        assert_eq!(result.total_cost, 0);
    }

    #[test]
    fn end_cost_affects_selected_candidate() {
        let dictionary = create_dictionary(
            "あ\t1\t1\t0\t文末コスト大\n\
             あ\t2\t2\t0\t文末コスト小\n",
        );

        let mut costs = TestConnectionCosts::default();

        costs.end_costs.insert(1, 100);

        let converter = KanjiConverter::new(&dictionary, &costs);
        let result = converter.convert("あ").unwrap();

        assert_eq!(result.surface(), "文末コスト小");
        assert_eq!(result.total_cost, 0);
    }

    #[test]
    fn conversion_fails_when_start_connection_is_unavailable() {
        let dictionary = create_dictionary("あ\t1\t1\t0\t亜\n");

        let mut costs = TestConnectionCosts::default();
        costs.unavailable_starts.insert(1);

        let converter = KanjiConverter::new(&dictionary, &costs);

        assert_eq!(converter.convert("あ"), Err(KanjiConversionError::NoPath));
    }

    #[test]
    fn conversion_fails_when_end_connection_is_unavailable() {
        let dictionary = create_dictionary("あ\t1\t1\t0\t亜\n");

        let mut costs = TestConnectionCosts::default();
        costs.unavailable_ends.insert(1);

        let converter = KanjiConverter::new(&dictionary, &costs);

        assert_eq!(converter.convert("あ"), Err(KanjiConversionError::NoPath));
    }

    #[test]
    fn diagnose_ii_to_omou_yo_conversion() {
        let reading = "いいとおもうよ";

        let dictionary = Dictionary::embedded();
        let connection_costs = crate::connection_costs::ConnectionCosts::embedded().unwrap();

        // 入力の各位置から、辞書に一致する読みを列挙する。
        for (char_index, (byte_index, _)) in reading.char_indices().enumerate() {
            let suffix = &reading[byte_index..];

            let matches: Vec<_> = dictionary
                .common_prefix_search(suffix)
                .iter()
                .map(|item| {
                    let surfaces: Vec<String> = item
                        .candidates
                        .iter()
                        .map(|entry| entry.surface.clone())
                        .collect();

                    (item.reading.to_string(), surfaces)
                })
                .collect();

            println!("位置={char_index}, 残りの読み={suffix:?}, 一致={matches:?}");
        }

        // 入力全体を Viterbi 変換する。
        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let result = converter.convert(reading);

        println!("Viterbi変換結果: {result:#?}");
    }

    #[test]
    fn preserves_exclamation_mark_when_converting() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let result = converter
            .convert("にほんご！")
            .expect("conversion should succeed with a trailing symbol");

        assert_eq!(result.surface(), "日本語！");
    }

    #[test]
    fn preserves_digits_inside_sentence_conversion() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let result = converter
            .convert("あしたは10じにいきます")
            .expect("conversion should succeed with digits in the reading");

        let surface = result.surface();

        assert!(
            surface.contains("10"),
            "the original digits should be preserved: {surface}"
        );
        assert!(
            surface.contains("明日"),
            "the Japanese part should still be converted: {surface}"
        );
        assert!(
            surface.contains("時"),
            "the Japanese part after the digits should still be converted: {surface}"
        );
        assert!(
            surface.contains("行きます"),
            "the sentence ending should still be converted: {surface}"
        );
        assert!(
            result
                .segments
                .iter()
                .any(|segment| segment.reading == "10"),
            "連続する数字は1つの文節であること: {:?}",
            result
                .segments
                .iter()
                .map(|segment| segment.reading.as_str())
                .collect::<Vec<_>>()
        );

        let numeric_segments: Vec<&ConversionSegment> = result
            .segments
            .iter()
            .filter(|segment| {
                !segment.reading.is_empty() && segment.reading.chars().all(|ch| ch.is_ascii_digit())
            })
            .collect();

        assert_eq!(numeric_segments.len(), 1, "連続数字は1つの文節になること");

        assert_eq!(numeric_segments[0].reading, "10");

        assert_eq!(
            numeric_segments[0].selected_candidate().unwrap().surface,
            "10"
        );
    }

    #[test]
    fn viterbi_merges_consecutive_digits_into_one_segment() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("connection costs should load");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let reading = "あしたは10じにいきます";

        // passthroughを経由せず、通常のViterbi探索を直接実行する。
        let result = converter
            .convert_contiguous(reading)
            .expect("Viterbi conversion should succeed");

        // 文節の読みを連結すると元の入力と一致する。
        let joined_reading: String = result
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        assert_eq!(joined_reading, reading);

        // 数字の文節は1つだけであること。
        let numeric_segments: Vec<_> = result
            .segments
            .iter()
            .filter(|segment| {
                !segment.reading.is_empty() && segment.reading.chars().all(|ch| ch.is_ascii_digit())
            })
            .collect();

        assert_eq!(numeric_segments.len(), 1);
        assert_eq!(numeric_segments[0].reading, "10");

        let numeric_segment = numeric_segments[0];

        assert_eq!(numeric_segment.start, 4);
        assert_eq!(numeric_segment.end, 6);

        assert_eq!(numeric_segment.selected_candidate().unwrap().surface, "10");

        // 文節の範囲が連続していること。
        for pair in result.segments.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }

        // 統合後の文節から再計算したコストと、
        // Viterbi探索の総コストが一致すること。
        let selected: Vec<_> = result
            .segments
            .iter()
            .map(|segment| segment.selected_candidate().unwrap())
            .collect();

        let first = selected.first().unwrap();

        let mut recomputed_cost = i64::from(connection_costs.start_cost(first.left_id).unwrap())
            + i64::from(first.word_cost);

        for pair in selected.windows(2) {
            let connection = connection_costs
                .transition_cost(pair[0].right_id, pair[1].left_id)
                .expect("connection should exist");

            recomputed_cost += i64::from(connection);
            recomputed_cost += i64::from(pair[1].word_cost);
        }

        let last = selected.last().unwrap();

        recomputed_cost += i64::from(connection_costs.end_cost(last.right_id).unwrap());

        assert_eq!(result.total_cost, recomputed_cost);
    }

    /// 変換精度評価用データ
    #[derive(Debug, Clone, Copy)]
    struct ConversionEvaluationCase {
        id: &'static str,
        reading: &'static str,
        expected: &'static str,
        expected_segmentation: &'static str,
    }

    /// 初期評価コーパス
    ///
    /// ここに登録する期待値は、改善目標であり、
    /// 現在の変換結果が必ず一致することを意味しない。
    const CONVERSION_EVALUATION_CASES: &[ConversionEvaluationCase] = &[
        // 文節分割・複合語
        ConversionEvaluationCase {
            id: "S01",
            reading: "はったよいち",
            expected: "八田与一",
            expected_segmentation: "はった / よいち",
        },
        ConversionEvaluationCase {
            id: "S02",
            reading: "ああかみかぜとくべつこうげきたい",
            expected: "嗚呼神風特別攻撃隊",
            expected_segmentation: "ああ / かみかぜ / とくべつ / こうげきたい",
        },
        ConversionEvaluationCase {
            id: "S03",
            reading: "とうきょうだいがくにかよう",
            expected: "東京大学に通う",
            expected_segmentation: "とうきょうだいがく / に / かよう",
        },
        ConversionEvaluationCase {
            id: "S04",
            reading: "きょうとにいく",
            expected: "京都に行く",
            expected_segmentation: "きょうと / に / いく",
        },
        ConversionEvaluationCase {
            id: "S05",
            reading: "かんきょうせいび",
            expected: "環境整備",
            expected_segmentation: "かんきょう / せいび",
        },
        // 同音異義語・文脈判断
        ConversionEvaluationCase {
            id: "H01",
            reading: "はしをわたる",
            expected: "橋を渡る",
            expected_segmentation: "はし / を / わたる",
        },
        ConversionEvaluationCase {
            id: "H02",
            reading: "はしでごはんをたべる",
            expected: "箸でご飯を食べる",
            expected_segmentation: "はし / で / ごはん / を / たべる",
        },
        ConversionEvaluationCase {
            id: "H03",
            reading: "あめがふる",
            expected: "雨が降る",
            expected_segmentation: "あめ / が / ふる",
        },
        ConversionEvaluationCase {
            id: "H04",
            reading: "あめをなめる",
            expected: "飴を舐める",
            expected_segmentation: "あめ / を / なめる",
        },
        ConversionEvaluationCase {
            id: "H05",
            reading: "きしゃがきしゃでかえる",
            expected: "記者が汽車で帰る",
            expected_segmentation: "きしゃ / が / きしゃ / で / かえる",
        },
        // 活用・文法・助詞
        ConversionEvaluationCase {
            id: "G01",
            reading: "うけつけでうけつける",
            expected: "受付で受け付ける",
            expected_segmentation: "うけつけ / で / うけつける",
        },
        ConversionEvaluationCase {
            id: "G02",
            reading: "きのうともだちにあった",
            expected: "昨日友達に会った",
            expected_segmentation: "きのう / ともだち / に / あった",
        },
        ConversionEvaluationCase {
            id: "G03",
            reading: "ほんをよんでいる",
            expected: "本を読んでいる",
            expected_segmentation: "ほん / を / よんで / いる",
        },
        ConversionEvaluationCase {
            id: "G04",
            reading: "かれがかいたぶんしょう",
            expected: "彼が書いた文章",
            expected_segmentation: "かれ / が / かいた / ぶんしょう",
        },
        ConversionEvaluationCase {
            id: "G05",
            reading: "しごとがおわったられんらくして",
            expected: "仕事が終わったら連絡して",
            expected_segmentation: "しごと / が / おわったら / れんらくして",
        },
        // 数字・数量表現
        ConversionEvaluationCase {
            id: "N01",
            reading: "2026ねん11がつ1にち",
            expected: "2026年11月1日",
            expected_segmentation: "2026 / ねん / 11 / がつ / 1 / にち",
        },
        ConversionEvaluationCase {
            id: "N02",
            reading: "3にんで2ほんのびんをかった",
            expected: "3人で2本の瓶を買った",
            expected_segmentation: "3 / にん / で / 2 / ほん / の / びん / を / かった",
        },
        ConversionEvaluationCase {
            id: "N03",
            reading: "えんぴつを1ぽん2ほん3ぼんかった",
            expected: "鉛筆を1本2本3本買った",
            expected_segmentation: "えんぴつ / を / 1 / ぽん / 2 / ほん / 3 / ぼん / かった",
        },
        ConversionEvaluationCase {
            id: "N04",
            reading: "1000えんのしょうひん",
            expected: "1000円の商品",
            expected_segmentation: "1000 / えん / の / しょうひん",
        },
        ConversionEvaluationCase {
            id: "N05",
            reading: "12.5ぱーせんと",
            expected: "12.5パーセント",
            expected_segmentation: "12.5 / ぱーせんと",
        },
        // 句読点・記号
        ConversionEvaluationCase {
            id: "P01",
            reading: "きょうはあめです。あしたははれです。",
            expected: "今日は雨です。明日は晴れです。",
            expected_segmentation: "きょう / は / あめ / です / 。 / あした / は / はれ / です / 。",
        },
        ConversionEvaluationCase {
            id: "P02",
            reading: "かれは「いく」といった。",
            expected: "彼は「行く」と言った。",
            expected_segmentation: "かれ / は / 「 / いく / 」 / と / いった / 。",
        },
        ConversionEvaluationCase {
            id: "P03",
            reading: "...",
            expected: "…",
            expected_segmentation: "記号変換",
        },
        ConversionEvaluationCase {
            id: "P04",
            reading: "やじるし",
            expected: "→",
            expected_segmentation: "やじるし",
        },
        ConversionEvaluationCase {
            id: "P05",
            reading: "なかぐろ",
            expected: "・",
            expected_segmentation: "なかぐろ",
        },
    ];

    /// 実際の埋め込み辞書・接続コストで評価コーパスを実行する。
    ///
    /// まだ期待値との一致をassertしない。
    /// まず現在の変換結果と文節境界を記録する。
    #[test]
    fn diagnose_conversion_evaluation_corpus() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let mut exact_matches = 0usize;
        let mut failed_conversions = 0usize;

        for case in CONVERSION_EVALUATION_CASES {
            println!();
            println!("========== {} ==========", case.id);
            println!("Reading  : {}", case.reading);
            println!("Expected : {}", case.expected);
            println!("Split    : {}", case.expected_segmentation);

            match converter.convert(case.reading) {
                Ok(result) => {
                    let actual = result.surface();
                    let is_match = actual == case.expected;

                    if is_match {
                        exact_matches += 1;
                    }

                    let segment_details: Vec<String> = result
                        .segments
                        .iter()
                        .map(|segment| {
                            let surface = segment
                                .selected_candidate()
                                .map(|candidate| candidate.surface.as_str())
                                .unwrap_or("<no candidate>");

                            format!(
                                "{} => {} [{}..{}]",
                                segment.reading, surface, segment.start, segment.end,
                            )
                        })
                        .collect();

                    println!("Actual   : {}", actual);
                    println!("Segments : {:#?}", segment_details);
                    println!("Cost     : {}", result.total_cost);
                    println!("Exact    : {}", is_match);
                }
                Err(error) => {
                    failed_conversions += 1;
                    println!("Conversion failed: {:?}", error);
                }
            }
        }

        println!();
        println!("========== SUMMARY ==========");
        println!("Cases          : {}", CONVERSION_EVALUATION_CASES.len());
        println!("Exact matches  : {}", exact_matches);
        println!("Failed         : {}", failed_conversions);
        println!(
            "Different      : {}",
            CONVERSION_EVALUATION_CASES.len() - exact_matches - failed_conversions
        );
    }

    /// 期待する分割経路について、辞書エントリと接続コストを調べる。
    #[test]
    fn diagnose_split_dictionary_entries() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let split_cases: &[(&str, &str, &[&str])] = &[
            ("S01", "はったよいち", &["はった", "よいち"]),
            (
                "S02",
                "ああかみかぜとくべつこうげきたい",
                &["ああ", "かみかぜ", "とくべつ", "こうげきたい"],
            ),
        ];

        for &(case_id, input, parts) in split_cases {
            println!();
            println!("========== {} ==========", case_id);
            println!("Input: {}", input);

            // 各分割単位が辞書に登録されているか調べる。
            for (part_index, &part) in parts.iter().enumerate() {
                let entries = dictionary.lookup(part);

                println!();
                println!("Part {}: {} ({} entries)", part_index, part, entries.len());

                for entry in entries.iter().take(5) {
                    println!(
                        "  surface={:?}, left_id={}, right_id={}, cost={}",
                        entry.surface, entry.left_id, entry.right_id, entry.cost
                    );
                }

                if entries.is_empty() {
                    println!("  *** DICTIONARY ENTRY NOT FOUND ***");
                }
            }

            // 文頭から最初の単語へ接続できるか調べる。
            println!();
            println!("Start connections:");

            if let Some(&first_part) = parts.first() {
                for entry in dictionary.lookup(first_part).iter().take(5) {
                    println!(
                        "  {} / left_id={} / start_cost={:?}",
                        entry.surface,
                        entry.left_id,
                        connection_costs.start_cost(entry.left_id)
                    );
                }
            }

            // 隣接する単語同士が接続可能か調べる。
            println!();
            println!("Transition connections:");

            for pair in parts.windows(2) {
                let previous_reading = pair[0];
                let next_reading = pair[1];

                let previous_entries = dictionary.lookup(previous_reading);

                let next_entries = dictionary.lookup(next_reading);

                println!("  {} -> {}", previous_reading, next_reading);

                let mut found_connection = false;

                for previous in previous_entries.iter().take(5) {
                    for next in next_entries.iter().take(5) {
                        if let Some(cost) =
                            connection_costs.transition_cost(previous.right_id, next.left_id)
                        {
                            found_connection = true;

                            println!(
                                "    {} (right_id={}) -> {} (left_id={}), cost={}",
                                previous.surface,
                                previous.right_id,
                                next.surface,
                                next.left_id,
                                cost
                            );
                        }
                    }
                }

                if !found_connection {
                    println!("    *** NO VALID TRANSITION ***");
                }
            }

            // 最後の単語から文末へ接続できるか調べる。
            println!();
            println!("End connections:");

            if let Some(&last_part) = parts.last() {
                for entry in dictionary.lookup(last_part).iter().take(5) {
                    println!(
                        "  {} / right_id={} / end_cost={:?}",
                        entry.surface,
                        entry.right_id,
                        connection_costs.end_cost(entry.right_id)
                    );
                }
            }
        }
    }

    /// 指定した入力の各位置から、Trieが取得する読みを診断する。
    #[test]
    fn diagnose_split_prefix_search() {
        let dictionary = Dictionary::embedded();

        let inputs = ["はったよいち", "ああかみかぜとくべつこうげきたい"];

        for input in inputs {
            println!();
            println!("========== PREFIX SEARCH ==========");
            println!("Input: {}", input);

            for (char_index, (byte_index, _)) in input.char_indices().enumerate() {
                let suffix = &input[byte_index..];

                let matches = dictionary.common_prefix_search(suffix);

                println!();
                println!("Position: {}, Remaining: {}", char_index, suffix);

                for matched in matches.iter().take(8) {
                    let surfaces: Vec<&str> = matched
                        .candidates
                        .iter()
                        .take(3)
                        .map(|entry| entry.surface.as_str())
                        .collect();

                    println!(
                        "  reading={:?}, entries={}, surfaces={:?}",
                        matched.reading,
                        matched.candidates.len(),
                        surfaces
                    );
                }

                if matches.is_empty() {
                    println!("  *** NO PREFIX MATCH ***");
                }
            }
        }
    }

    /// 同音異義語や誤変換が発生した入力の候補順位を診断する。
    #[test]
    fn diagnose_ambiguous_candidate_ranking() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let cases = [
            ("H01", "はしをわたる"),
            ("H02", "はしでごはんをたべる"),
            ("H03", "あめがふる"),
            ("H04", "あめをなめる"),
            ("H05", "きしゃがきしゃでかえる"),
            ("G02", "きのうともだちにあった"),
            ("P02", "かれは「いく」といった"),
        ];

        for (case_id, reading) in cases {
            println!();
            println!("========== {} ==========", case_id);
            println!("Input: {}", reading);

            let result = match converter.convert(reading) {
                Ok(result) => result,
                Err(error) => {
                    println!("Conversion failed: {:?}", error);
                    continue;
                }
            };

            println!("Surface: {}", result.surface());
            println!("Total cost: {}", result.total_cost);

            for (segment_index, segment) in result.segments.iter().enumerate() {
                println!();
                println!(
                    "Segment {}: {} [{}..{}]",
                    segment_index, segment.reading, segment.start, segment.end
                );

                println!("Selected index: {}", segment.selected_index);

                for (rank, candidate) in segment.candidates.iter().take(10).enumerate() {
                    println!(
                        "  Rank {}: surface={:?}, \
                         contextual_cost={}, word_cost={}, \
                         left_id={}, right_id={}{}",
                        rank + 1,
                        candidate.surface,
                        candidate.contextual_cost,
                        candidate.word_cost,
                        candidate.left_id,
                        candidate.right_id,
                        if rank == segment.selected_index {
                            " [SELECTED]"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
    }

    /// 選択された前後の文節に対して、
    /// 各候補の接続コストを個別に確認する。
    ///
    /// 注意:
    /// 前後の文節は現在の最良経路を使用する。
    /// 候補ごとの最適な前後経路を再探索するものではない。
    #[test]
    fn diagnose_local_transition_costs() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let cases = [
            ("H03", "あめがふる"),
            ("H05", "きしゃがきしゃでかえる"),
            ("G02", "きのうともだちにあった"),
            ("P02", "かれは「いく」といった"),
        ];

        for (case_id, reading) in cases {
            println!();
            println!("========== {} ==========", case_id);

            let result = converter
                .convert(reading)
                .expect("conversion should succeed");

            println!("Input  : {}", reading);
            println!("Output : {}", result.surface());

            for (index, segment) in result.segments.iter().enumerate() {
                let previous = index
                    .checked_sub(1)
                    .and_then(|i| result.segments.get(i))
                    .and_then(|s| s.selected_candidate());

                let next = result
                    .segments
                    .get(index + 1)
                    .and_then(|s| s.selected_candidate());

                println!();
                println!("Segment: {}", segment.reading);

                for (rank, candidate) in segment.candidates.iter().take(6).enumerate() {
                    let left_cost = match previous {
                        Some(previous) => {
                            connection_costs.transition_cost(previous.right_id, candidate.left_id)
                        }
                        None => connection_costs.start_cost(candidate.left_id),
                    };

                    let right_cost = match next {
                        Some(next) => {
                            connection_costs.transition_cost(candidate.right_id, next.left_id)
                        }
                        None => connection_costs.end_cost(candidate.right_id),
                    };

                    println!("Rank {}: {}", rank + 1, candidate.surface);

                    println!(
                        "  IDs: left={}, right={}",
                        candidate.left_id, candidate.right_id
                    );

                    println!("  Word cost: {}", candidate.word_cost);

                    println!("  Left connection: {:?}", left_cost);

                    println!("  Right connection: {:?}", right_cost);

                    println!(
                        "  Global contextual cost: {}{}",
                        candidate.contextual_cost,
                        if rank == segment.selected_index {
                            " [SELECTED]"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn nbest_returns_different_segmentations() {
        let dictionary = create_dictionary(
            "あい\t1\t1\t0\t愛\n\
            あ\t2\t2\t10\t亜\n\
            い\t3\t3\t10\t胃\n",
        );

        let costs = TestConnectionCosts::default();
        let converter = KanjiConverter::new(&dictionary, &costs);

        let results = converter.convert_nbest("あい", 5).unwrap();

        assert_eq!(results.len(), 2);

        assert_eq!(results[0].surface(), "愛");
        assert_eq!(results[0].total_cost, 0);

        assert_eq!(results[1].surface(), "亜胃");
        assert_eq!(results[1].total_cost, 20);

        let first_readings: Vec<&str> = results[0]
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        let second_readings: Vec<&str> = results[1]
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        assert_eq!(first_readings, vec!["あい"]);
        assert_eq!(second_readings, vec!["あ", "い"]);
    }

    #[test]
    fn nbest_limit_one_matches_existing_convert() {
        let dictionary = create_dictionary(
            "あい\t1\t1\t0\t愛\n\
            あ\t2\t2\t10\t亜\n\
            い\t3\t3\t10\t胃\n",
        );

        let costs = TestConnectionCosts::default();
        let converter = KanjiConverter::new(&dictionary, &costs);

        let normal = converter.convert("あい").unwrap();

        let nbest = converter.convert_nbest("あい", 1).unwrap();

        assert_eq!(nbest.len(), 1);
        assert_eq!(nbest[0].surface(), normal.surface());
        assert_eq!(nbest[0].total_cost, normal.total_cost);

        let normal_readings: Vec<&str> = normal
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        let nbest_readings: Vec<&str> = nbest[0]
            .segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();

        assert_eq!(nbest_readings, normal_readings);
    }

    #[test]
    fn nbest_zero_limit_returns_empty_results() {
        let dictionary = create_dictionary("あ\t1\t1\t0\t亜\n");

        let costs = TestConnectionCosts::default();
        let converter = KanjiConverter::new(&dictionary, &costs);

        let results = converter.convert_nbest("あ", 0).unwrap();

        assert!(results.is_empty());
    }

    #[test]
    fn nbest_removes_duplicate_visible_paths() {
        let dictionary = create_dictionary(
            "あ\t1\t1\t0\t亜\n\
            あ\t1\t1\t0\t亜\n",
        );

        let costs = TestConnectionCosts::default();
        let converter = KanjiConverter::new(&dictionary, &costs);

        let results = converter.convert_nbest("あ", 5).unwrap();

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].surface(), "亜");
    }

    /// 実際の埋め込み辞書と接続コストを使って、
    /// N-bestの変換経路を診断する。
    #[test]
    fn diagnose_nbest_embedded_dictionary() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let cases = [
            ("S01", "はったよいち"),
            ("S02", "ああかみかぜとくべつこうげきたい"),
            ("S05", "かんきょうせいび"),
            ("H03", "あめがふる"),
            ("H05", "きしゃがきしゃでかえる"),
        ];

        for (case_id, reading) in cases {
            println!();
            println!("========== {} ==========", case_id);
            println!("Input: {}", reading);

            match converter.convert_nbest(reading, 10) {
                Ok(results) => {
                    println!("Result count: {}", results.len());

                    for (rank, result) in results.iter().enumerate() {
                        println!();
                        println!("--- Path {} ---", rank + 1);
                        println!("Surface: {}", result.surface());
                        println!("Total cost: {}", result.total_cost);

                        for segment in &result.segments {
                            let surface = segment
                                .selected_candidate()
                                .map(|candidate| candidate.surface.as_str())
                                .unwrap_or("<none>");

                            println!(
                                "  {} => {} [{}..{}]",
                                segment.reading, surface, segment.start, segment.end
                            );
                        }
                    }
                }
                Err(error) => {
                    println!("Conversion failed: {:?}", error);
                }
            }
        }
    }

    #[test]
    fn diagnose_nbest_target_paths() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let cases = [
            (
                "S01",
                "はったよいち",
                vec!["はった", "よいち"],
                vec!["八田", "与一"],
            ),
            (
                "S02",
                "ああかみかぜとくべつこうげきたい",
                vec!["ああ", "かみかぜ", "とくべつ", "こうげきたい"],
                vec!["嗚呼", "神風", "特別", "攻撃隊"],
            ),
            (
                "H05",
                "きしゃがきしゃでかえる",
                vec!["きしゃ", "が", "きしゃ", "で", "かえる"],
                vec!["記者", "が", "汽車", "で", "帰る"],
            ),
        ];

        for (case_id, reading, expected_readings, expected_surfaces) in cases {
            println!();
            println!("========== {} ==========", case_id);

            let results = converter
                .convert_nbest(reading, 100)
                .expect("conversion should succeed");

            let mut found = false;

            for (rank, result) in results.iter().enumerate() {
                let actual_readings: Vec<&str> = result
                    .segments
                    .iter()
                    .map(|segment| segment.reading.as_str())
                    .collect();

                let actual_surfaces: Vec<&str> = result
                    .segments
                    .iter()
                    .filter_map(|segment| {
                        segment
                            .selected_candidate()
                            .map(|candidate| candidate.surface.as_str())
                    })
                    .collect();

                if actual_readings == expected_readings && actual_surfaces == expected_surfaces {
                    found = true;

                    println!("Target found: rank {}", rank + 1);
                    println!("Surface: {}", result.surface());
                    println!("Total cost: {}", result.total_cost);
                    break;
                }
            }

            if !found {
                println!("Target not found in top {} paths", results.len());
            }
        }
    }

    /// 目的の文節経路のコストとN-bestの順位を比較する。
    #[test]
    fn diagnose_expected_path_costs() {
        let dictionary = Dictionary::embedded();

        let connection_costs = crate::connection_costs::ConnectionCosts::embedded()
            .expect("embedded connection costs must be valid");

        let converter = KanjiConverter::new(dictionary, &connection_costs);

        let cases: &[(&str, &str, &[&str], &[&str])] = &[
            (
                "S01",
                "はったよいち",
                &["はった", "よいち"],
                &["八田", "与一"],
            ),
            (
                "S02",
                "ああかみかぜとくべつこうげきたい",
                &["ああ", "かみかぜ", "とくべつ", "こうげきたい"],
                &["嗚呼", "神風", "特別", "攻撃隊"],
            ),
            (
                "H05",
                "きしゃがきしゃでかえる",
                &["きしゃ", "が", "きしゃ", "で", "かえる"],
                &["記者", "が", "汽車", "で", "帰る"],
            ),
        ];

        for &(case_id, reading, expected_readings, expected_surfaces) in cases {
            println!();
            println!("========== {} ==========", case_id);

            let expected_cost = score_exact_path(
                dictionary,
                &connection_costs,
                expected_readings,
                expected_surfaces,
            );

            println!("Expected path cost: {:?}", expected_cost);

            let results = converter
                .convert_nbest(reading, 500)
                .expect("conversion should succeed");

            let rank = results.iter().position(|result| {
                let actual_readings: Vec<&str> = result
                    .segments
                    .iter()
                    .map(|segment| segment.reading.as_str())
                    .collect();

                let actual_surfaces: Vec<&str> = result
                    .segments
                    .iter()
                    .filter_map(|segment| {
                        segment
                            .selected_candidate()
                            .map(|candidate| candidate.surface.as_str())
                    })
                    .collect();

                actual_readings == expected_readings && actual_surfaces == expected_surfaces
            });

            println!("N-best rank: {:?}", rank.map(|index| index + 1));

            println!("Returned paths: {}", results.len());

            if let Some(target_index) = rank {
                let display_start = target_index.saturating_sub(5);
                let display_end = (target_index + 6).min(results.len());

                println!("\n--- Paths around target ---");

                for index in display_start..display_end {
                    let result = &results[index];

                    let segments: Vec<String> = result
                        .segments
                        .iter()
                        .map(|segment| {
                            let surface = segment
                                .selected_candidate()
                                .map(|candidate| candidate.surface.as_str())
                                .unwrap_or("<none>");

                            format!("{} => {}", segment.reading, surface)
                        })
                        .collect();

                    println!(
                        "Rank {}: cost={}, surface={}, segments={:?}",
                        index + 1,
                        result.total_cost,
                        result.surface(),
                        segments
                    );
                }
            }

            println!(
                "Last returned path cost: {:?}",
                results.last().map(|result| result.total_cost)
            );
        }
    }
}
