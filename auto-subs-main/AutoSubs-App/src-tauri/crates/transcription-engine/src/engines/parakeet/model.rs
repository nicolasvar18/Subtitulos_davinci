//! Parakeet/Orukeet (NeMo TDT) ONNX inference, adapted from transcribe-rs 0.3.11
//! (`src/onnx/parakeet`, MIT licensed, https://github.com/cjpais/transcribe-rs)
//! so the decode loop can carry keyword biasing. Session setup and vocab
//! loading still come from transcribe-rs. Both decoders follow the durations
//! the TDT joint network predicts, which is what makes the word times usable,
//! and report the log-probability of every token.
//! With key terms, [`ParakeetModel::decode_sequence_boosted`] listens again with a
//! beam search fused with a [`crate::keyword_boost::KeywordGraph`], in the style of
//! NeMo's GPU-PB (arXiv 2508.07014) `malsd_batch` decoder, and [`super::terms`]
//! takes the terms from it.

use ndarray::{Array, Array1, Array2, Array3, ArrayD, ArrayViewD, IxDyn};
use once_cell::sync::Lazy;
use ort::inputs;
use ort::session::Session;
use ort::value::TensorRef;
use regex::Regex;
use std::path::Path;

use crate::vendor::decode::tokens::load_vocab;
use crate::vendor::onnx::{session, Quantization};
use crate::vendor::{TranscribeError, TranscriptionResult, TranscriptionSegment};

use super::terms;
use crate::keyword_boost::{KeywordGraph, DEFAULT_BEAM_SIZE};

type DecoderState = (Array3<f32>, Array3<f32>);

const SUBSAMPLING_FACTOR: usize = 8;
const WINDOW_SIZE: f32 = 0.01;
const MAX_TOKENS_PER_STEP: usize = 10;
/// How much the search favours the key terms. Strong, since a term is only written where
/// it sounds like what was heard.
const SEARCH_ALPHA: f32 = 4.0;

static DECODE_SPACE_RE: Lazy<Result<Regex, regex::Error>> =
    Lazy::new(|| Regex::new(r"\A\s|\s\B|(\s)\b"));

/// A token as the decoder emitted it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Emission {
    token: i32,
    /// Encoder frame it starts on.
    frame: usize,
    /// Encoder frames the model says it lasts. Zero when the next token starts
    /// on the same frame.
    frames: usize,
    logp: f64,
}

/// An emission with its text and times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Token {
    pub text: String,
    pub t_start: f32,
    pub t_end: f32,
    pub logp: f64,
}

/// The joint network's answer for one frame.
struct Step {
    token: i32,
    logp: f64,
    /// Frames the model wants to advance; zero stays on this one.
    skip: usize,
}

/// Index of the largest value, the first one on a tie.
fn argmax(values: &[f32]) -> usize {
    let mut best = 0;
    for (i, &v) in values.iter().enumerate() {
        if v > values[best] {
            best = i;
        }
    }
    best
}

/// Split the joint output into vocabulary and duration logits. The duration
/// classes of Parakeet TDT are 0 to 4 frames, so the class is the frame count.
/// Models without duration logits always answer zero, which gives plain RNN-T
/// stepping.
fn split_logits(logits: &[f32], vocab_size: usize) -> (&[f32], usize) {
    let (vocab, durations) = logits.split_at(vocab_size.min(logits.len()));
    (vocab, if durations.is_empty() { 0 } else { argmax(durations) })
}

/// Frames to move after a step. Blank always moves on, and so does a frame that
/// already produced as many tokens as allowed, so decoding always ends.
fn frames_to_advance(is_blank: bool, skip: usize, emitted_here: usize) -> usize {
    if skip == 0 && (is_blank || emitted_here >= MAX_TOKENS_PER_STEP) {
        1
    } else {
        skip
    }
}

struct TimestampedResult {
    text: String,
    tokens: Vec<Token>,
}

pub struct ParakeetModel {
    encoder: Session,
    decoder_joint: Session,
    preprocessor: Session,
    vocab: Vec<String>,
    blank_idx: i32,
    vocab_size: usize,
    /// Keyword boosting tree and its terms; `None` keeps the exact greedy path.
    boost: Option<(KeywordGraph, Vec<String>)>,
    /// Decode-time boost multiplier (NeMo `boosting_tree_alpha`).
    boost_alpha: f32,
    /// Cancellation probe polled inside the (slower) boosted decode loop.
    abort: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl ParakeetModel {
    pub fn load(model_dir: &Path, quantization: &Quantization) -> Result<Self, TranscribeError> {
        let encoder_path = session::resolve_model_path(model_dir, "encoder-model", quantization);
        let decoder_path =
            session::resolve_model_path(model_dir, "decoder_joint-model", quantization);
        let preprocessor_path = model_dir.join("nemo128.onnx");

        let encoder = session::create_session(&encoder_path)?;
        let decoder_joint = session::create_session(&decoder_path)?;
        let preprocessor = session::create_session(&preprocessor_path)?;

        let vocab_path = model_dir.join("vocab.txt");
        let (vocab, blank_idx) = load_vocab(&vocab_path)?;
        let blank_idx = blank_idx.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Missing <blk> token in vocabulary",
            )
        })?;
        let vocab_size = vocab.len();

        Ok(Self {
            encoder,
            decoder_joint,
            preprocessor,
            vocab,
            blank_idx,
            vocab_size,
            boost: None,
            boost_alpha: SEARCH_ALPHA,
            abort: None,
        })
    }

    /// Set a cancellation probe polled every few encoder frames during
    /// boosted decode (the greedy path decodes a chunk fast enough that the
    /// pipeline-level check between chunks is sufficient).
    pub fn set_abort(&mut self, abort: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>) {
        self.abort = abort;
    }

    /// Compile a boosting tree from keyword phrases against this model's vocab.
    /// Keywords that cannot be tokenized are skipped; if none survive, decoding
    /// stays on the greedy path.
    pub fn set_keywords(&mut self, keywords: &[String], alpha: Option<f32>) {
        self.boost = KeywordGraph::from_keywords(&self.vocab, keywords).map(|graph| (graph, keywords.to_vec()));
        self.boost_alpha = alpha.unwrap_or(SEARCH_ALPHA);
        if keywords.is_empty() {
            self.boost = None;
        }
        if self.boost.is_none() && !keywords.is_empty() {
            tracing::warn!("No keywords could be tokenized for this Parakeet vocabulary");
        }
    }

    /// Transcribe a chunk, returning word-granularity segments.
    ///
    /// Applies leading silence padding (default 250 ms) and adjusts
    /// timestamps.
    pub fn transcribe_with(
        &mut self,
        samples: &[f32],
    ) -> Result<TranscriptionResult, TranscribeError> {
        const LEAD_MS: u32 = 250;
        let padded = crate::audio::prepend_silence(samples, LEAD_MS);
        let timestamped_result = self.transcribe_samples_internal(padded)?;
        let segments = words_from_tokens(&timestamped_result.tokens);

        let mut result = TranscriptionResult {
            text: timestamped_result.text,
            segments: Some(segments),
        };
        result.offset_timestamps(-(LEAD_MS as f32 / 1000.0));
        Ok(result)
    }

    fn preprocess(
        &mut self,
        waveforms: &ArrayViewD<f32>,
        waveforms_lens: &ArrayViewD<i64>,
    ) -> Result<(ArrayD<f32>, ArrayD<i64>), TranscribeError> {
        let t_waveforms = TensorRef::from_array_view(waveforms.view())?;
        let t_waveforms_lens = TensorRef::from_array_view(waveforms_lens.view())?;
        let inputs = inputs![
            "waveforms" => t_waveforms,
            "waveforms_lens" => t_waveforms_lens,
        ];
        let outputs = self.preprocessor.run(inputs)?;

        let features = outputs
            .get("features")
            .ok_or_else(|| TranscribeError::Inference("Missing output: features".to_string()))?
            .try_extract_array()?;
        let features_lens = outputs
            .get("features_lens")
            .ok_or_else(|| TranscribeError::Inference("Missing output: features_lens".to_string()))?
            .try_extract_array()?;

        Ok((features.to_owned(), features_lens.to_owned()))
    }

    fn encode(
        &mut self,
        audio_signal: &ArrayViewD<f32>,
        length: &ArrayViewD<i64>,
    ) -> Result<(ArrayD<f32>, ArrayD<i64>), TranscribeError> {
        let t_audio_signal = TensorRef::from_array_view(audio_signal.view())?;
        let t_length = TensorRef::from_array_view(length.view())?;
        let inputs = inputs![
            "audio_signal" => t_audio_signal,
            "length" => t_length,
        ];
        let outputs = self.encoder.run(inputs)?;

        let encoder_output = outputs
            .get("outputs")
            .ok_or_else(|| TranscribeError::Inference("Missing output: outputs".to_string()))?
            .try_extract_array()?;
        let encoded_lengths = outputs
            .get("encoded_lengths")
            .ok_or_else(|| {
                TranscribeError::Inference("Missing output: encoded_lengths".to_string())
            })?
            .try_extract_array()?;

        let encoder_output = encoder_output.permuted_axes(IxDyn(&[0, 2, 1]));

        Ok((encoder_output.to_owned(), encoded_lengths.to_owned()))
    }

    fn create_decoder_state(&self) -> Result<DecoderState, TranscribeError> {
        let inputs = self.decoder_joint.inputs();

        let state1_shape = inputs
            .iter()
            .find(|input| input.name() == "input_states_1")
            .ok_or_else(|| TranscribeError::Inference("Missing input: input_states_1".to_string()))?
            .dtype()
            .tensor_shape()
            .ok_or_else(|| {
                TranscribeError::Inference(
                    "Failed to get tensor shape for input_states_1".to_string(),
                )
            })?;

        let state2_shape = inputs
            .iter()
            .find(|input| input.name() == "input_states_2")
            .ok_or_else(|| TranscribeError::Inference("Missing input: input_states_2".to_string()))?
            .dtype()
            .tensor_shape()
            .ok_or_else(|| {
                TranscribeError::Inference(
                    "Failed to get tensor shape for input_states_2".to_string(),
                )
            })?;

        let state1 = Array::zeros((state1_shape[0] as usize, 1, state1_shape[2] as usize));

        let state2 = Array::zeros((state2_shape[0] as usize, 1, state2_shape[2] as usize));

        Ok((state1, state2))
    }

    /// One prediction+joint step: feed the hypothesis's last token and LSTM
    /// states against a single encoder frame, returning joint logits and the
    /// successor states used when a non-blank token is emitted.
    fn decode_step(
        &mut self,
        prev_token: i32,
        prev_state: &DecoderState,
        encoder_out: &ArrayViewD<f32>,
    ) -> Result<(ArrayD<f32>, DecoderState), TranscribeError> {
        let encoder_outputs = encoder_out
            .to_owned()
            .insert_axis(ndarray::Axis(0))
            .insert_axis(ndarray::Axis(2));
        let targets = Array2::from_shape_vec((1, 1), vec![prev_token])?;
        let target_length = Array1::from_vec(vec![1]);

        let t_encoder_outputs = TensorRef::from_array_view(encoder_outputs.view())?;
        let t_targets = TensorRef::from_array_view(targets.view())?;
        let t_target_length = TensorRef::from_array_view(target_length.view())?;
        let t_input_states_1 = TensorRef::from_array_view(prev_state.0.view())?;
        let t_input_states_2 = TensorRef::from_array_view(prev_state.1.view())?;
        let inputs = inputs![
            "encoder_outputs" => t_encoder_outputs,
            "targets" => t_targets,
            "target_length" => t_target_length,
            "input_states_1" => t_input_states_1,
            "input_states_2" => t_input_states_2,
        ];

        let outputs = self.decoder_joint.run(inputs)?;

        let logits = outputs
            .get("outputs")
            .ok_or_else(|| TranscribeError::Inference("Missing output: outputs".to_string()))?
            .try_extract_array()?;
        let state1 = outputs
            .get("output_states_1")
            .ok_or_else(|| {
                TranscribeError::Inference("Missing output: output_states_1".to_string())
            })?
            .try_extract_array()?;
        let state2 = outputs
            .get("output_states_2")
            .ok_or_else(|| {
                TranscribeError::Inference("Missing output: output_states_2".to_string())
            })?
            .try_extract_array()?;

        let logits = logits.remove_axis(ndarray::Axis(0));

        let state1_3d = state1.to_owned().into_dimensionality::<ndarray::Ix3>()?;
        let state2_3d = state2.to_owned().into_dimensionality::<ndarray::Ix3>()?;

        Ok((logits.to_owned(), (state1_3d, state2_3d)))
    }

    fn transcribe_samples_internal(
        &mut self,
        samples: Vec<f32>,
    ) -> Result<TimestampedResult, TranscribeError> {
        let batch_size = 1;
        let samples_len = samples.len();

        let waveforms = Array2::from_shape_vec((batch_size, samples_len), samples)?.into_dyn();
        let waveforms_lens = Array1::from_vec(vec![samples_len as i64]).into_dyn();

        let (features, features_lens) = self.preprocess(&waveforms.view(), &waveforms_lens.view())?;
        let (encoder_out, encoder_out_lens) =
            self.encode(&features.view(), &features_lens.view())?;

        // Take the graph out of `self` so the decode methods can borrow `self`
        // mutably while scoring against it; restore it afterwards.
        let boost = self.boost.take();
        let mut results = Vec::new();
        for (encodings, &encodings_len) in encoder_out.outer_iter().zip(encoder_out_lens.iter()) {
            let encodings = &encodings.view();
            let heard = self.decode_sequence(encodings, encodings_len as usize).map(|e| self.tokens(&e));
            let tokens = heard.and_then(|heard| match &boost {
                Some((graph, terms)) => terms::apply(heard, terms, || {
                    let found = self.decode_sequence_boosted(encodings, encodings_len as usize, graph)?;
                    Ok(self.tokens(&found))
                }),
                None => Ok(heard),
            });
            results.push(tokens.map(TimestampedResult::new));
        }
        self.boost = boost;

        results.into_iter().next().unwrap_or_else(|| {
            Err(TranscribeError::Inference("No transcription result returned".to_string()))
        })
    }

    /// Greedy TDT decode: take the best token on each frame and move ahead by
    /// the duration the model predicts for it.
    fn decode_sequence(
        &mut self,
        encodings: &ArrayViewD<f32>,
        encodings_len: usize,
    ) -> Result<Vec<Emission>, TranscribeError> {
        let mut state = self.create_decoder_state()?;
        let mut emissions: Vec<Emission> = Vec::new();
        let mut t = 0;
        let mut emitted_here = 0;

        while t < encodings_len {
            let frame = encodings.slice(ndarray::s![t, ..]).to_owned().into_dyn();
            let last = emissions.last().map_or(self.blank_idx, |e| e.token);
            let (logits, new_state) = self.decode_step(last, &state, &frame.view())?;
            let step = self.read_step(&logits)?;

            let is_blank = step.token == self.blank_idx;
            if !is_blank {
                state = new_state;
                emitted_here += 1;
                emissions.push(Emission {
                    token: step.token,
                    frame: t,
                    frames: step.skip,
                    logp: step.logp,
                });
            }
            let advance = frames_to_advance(is_blank, step.skip, emitted_here);
            if advance > 0 {
                t += advance;
                emitted_here = 0;
            }
        }

        Ok(emissions)
    }

    fn read_step(&self, logits: &ArrayD<f32>) -> Result<Step, TranscribeError> {
        let logits = logits
            .as_slice()
            .ok_or_else(|| TranscribeError::Inference("Logits not contiguous".to_string()))?;
        let (vocab, skip) = split_logits(logits, self.vocab_size);
        let token = argmax(vocab);
        Ok(Step { token: token as i32, logp: log_softmax(vocab)[token], skip })
    }

    /// Beam-search TDT decode fused with the keyword graph — the CPU/Rust
    /// counterpart of NeMo's `malsd_batch` + GPU-PB.
    ///
    /// Each hypothesis carries its own decoder states, emitted tokens, and
    /// boosting-tree position. Per encoder frame, the hypotheses standing on it
    /// expand over their top-`beam_size` tokens and move ahead by the duration
    /// the model predicts; one that stays on the frame re-enters the decoder,
    /// up to `MAX_TOKENS_PER_STEP` times. Ranking is
    /// `model log-softmax + alpha * graph bonus`, mirroring the fused LM score.
    fn decode_sequence_boosted(
        &mut self,
        encodings: &ArrayViewD<f32>,
        encodings_len: usize,
        graph: &KeywordGraph,
    ) -> Result<Vec<Emission>, TranscribeError> {
        const BEAM: usize = DEFAULT_BEAM_SIZE;
        let alpha = self.boost_alpha as f64;

        struct Hyp {
            emissions: Vec<Emission>,
            state: DecoderState,
            /// Sum of log-softmax over emitted tokens and blanks.
            score: f64,
            /// Accumulated bonus of the current keyword path, always equal to
            /// `node_score(trie)` (refunded on divergence).
            boost: f64,
            /// Permanent bonus locked in by completed keywords.
            committed: f64,
            /// Trie node and path score of each completed keyword — used to
            /// tell how much of `boost` is already inside `committed` when a
            /// keyword extends a completed prefix. Nested commits keep the
            /// deepest one's score (it already contains the shallower ones).
            commits: Vec<(usize, f64)>,
            /// Ranking bonus: `committed` plus the part of `boost` not yet
            /// covered by a commit on the current path.
            bonus: f64,
            trie: usize,
        }

        impl Hyp {
            fn rank(&self, alpha: f64) -> f64 {
                self.score + alpha * self.bonus
            }
        }

        /// Bonus bookkeeping for emitting `token` from `hyp`: the new trie
        /// state, permanent credit, live path score, ranking bonus, and
        /// whether a keyword completed. The beam's candidate shortlist uses
        /// the same formula as the actual expansion, so shortlisting by
        /// post-emit rank never drops a candidate the beam would have
        /// favored — and it never has to copy commit histories to do so.
        fn emit_bonus(
            graph: &KeywordGraph,
            hyp: &Hyp,
            token: i32,
        ) -> (usize, f64, f64, f64, bool) {
            let (bonus, trie) = graph.advance(hyp.trie, token);
            let boost = hyp.boost + bonus as f64;
            // Strict ancestors only: reaching a node that already completed
            // the same keyword is a new occurrence ("cat cat") and credits
            // in full.
            let covered = hyp
                .commits
                .iter()
                .filter(|&&(node, _)| node != trie && graph.is_ancestor(node, trie))
                .map(|&(_, s)| s)
                .fold(0.0f64, f64::max);
            let mut committed = hyp.committed;
            let mut bonus_rank = committed + boost - covered;
            let completed = graph.is_terminal(trie);
            if completed {
                committed += boost - covered;
                bonus_rank = committed;
            }
            (trie, committed, boost, bonus_rank, completed)
        }

        let initial_state = self.create_decoder_state()?;
        /// Keep the best `BEAM` hypotheses, best first.
        fn prune(hyps: &mut Vec<Hyp>, alpha: f64) {
            hyps.sort_by(|a, b| b.rank(alpha).total_cmp(&a.rank(alpha)));
            hyps.truncate(BEAM);
        }

        // Hypotheses waiting on a later frame. Everything that reaches the end
        // of the audio collects in the last bucket.
        let mut waiting: std::collections::BTreeMap<usize, Vec<Hyp>> = Default::default();
        waiting.insert(0, vec![Hyp {
            emissions: Vec::new(),
            state: initial_state,
            score: 0.0,
            boost: 0.0,
            committed: 0.0,
            commits: Vec::new(),
            bonus: 0.0,
            // Parakeet's BPE pieces carry the word-start marker inside the
            // piece, so hypotheses start at the root.
            trie: graph.initial_state(None),
        }]);

        for t in 0..encodings_len {
            // The boosted loop can issue dozens of decoder calls per frame;
            // poll cancellation regularly so a long chunk still stops promptly.
            if t % 16 == 0 && self.abort.as_ref().map(|a| a()).unwrap_or(false) {
                return Err(TranscribeError::Inference("Transcription cancelled".to_string()));
            }
            let Some(mut active) = waiting.remove(&t) else { continue };
            prune(&mut active, alpha);
            let encoder_step_dyn = encodings.slice(ndarray::s![t, ..]).to_owned().into_dyn();

            for round in 1..=MAX_TOKENS_PER_STEP {
                if active.is_empty() {
                    break;
                }
                let mut next_active: Vec<Hyp> = Vec::new();
                for hyp in active.into_iter() {
                    let (probs, new_state) = self.decode_step(
                        hyp.emissions.last().map_or(self.blank_idx, |e| e.token),
                        &hyp.state,
                        &encoder_step_dyn.view(),
                    )?;

                    let logits_slice = probs
                        .as_slice()
                        .ok_or_else(|| TranscribeError::Inference("Logits not contiguous".to_string()))?;
                    let (vocab_logits, skip) = split_logits(logits_slice, self.vocab_size);
                    let log_probs = log_softmax(vocab_logits);
                    let mut place = |hyp: Hyp, is_blank: bool| match frames_to_advance(is_blank, skip, round) {
                        0 => next_active.push(hyp),
                        n => waiting.entry((t + n).min(encodings_len)).or_default().push(hyp),
                    };

                    // Candidates: the raw top-BEAM tokens plus blank plus
                    // every token the keyword graph can advance on from this
                    // hypothesis — boosting must be able to pull a keyword
                    // token into the candidate set even when the model ranks
                    // it below the beam. Top-K is kept by bounded insertion,
                    // not a full vocab sort.
                    let mut top: Vec<(i32, f64)> = Vec::with_capacity(BEAM + 1);
                    for (idx, &lp) in log_probs.iter().enumerate() {
                        if top.len() == BEAM && lp <= top[BEAM - 1].1 {
                            continue;
                        }
                        let pos = top.partition_point(|&(_, s)| s >= lp);
                        top.insert(pos, (idx as i32, lp));
                        if top.len() > BEAM {
                            top.pop();
                        }
                    }
                    if !top.iter().any(|&(token, _)| token == self.blank_idx) {
                        top.push((self.blank_idx, log_probs[self.blank_idx as usize]));
                    }
                    // Keyword candidates: only the trie transitions whose
                    // post-emit rank could plausibly survive pruning — the
                    // best BEAM of them — so a large keyword list can't
                    // explode the per-round expansion count. Ranked exactly
                    // like the expansion does (score + alpha * bonus, with
                    // committed keyword credit included), so a viable
                    // following keyword is never dropped pre-emptively.
                    let mut kw: Vec<(i32, f64)> = Vec::with_capacity(BEAM + 1);
                    for &token in graph.transitions(hyp.trie).keys() {
                        let (_, _, _, bonus_rank, _) = emit_bonus(graph, &hyp, token);
                        let rank = hyp.score + log_probs[token as usize] + alpha * bonus_rank;
                        if kw.len() == BEAM && rank <= kw[BEAM - 1].1 {
                            continue;
                        }
                        let pos = kw.partition_point(|&(_, s)| s >= rank);
                        kw.insert(pos, (token, rank));
                        if kw.len() > BEAM {
                            kw.pop();
                        }
                    }
                    for (token, _) in kw {
                        if !top.iter().any(|&(t2, _)| t2 == token) {
                            top.push((token, log_probs[token as usize]));
                        }
                    }

                    for (token, logp) in top {
                        if token == self.blank_idx {
                            place(Hyp {
                                emissions: hyp.emissions.clone(),
                                state: hyp.state.clone(),
                                score: hyp.score + logp,
                                boost: hyp.boost,
                                committed: hyp.committed,
                                commits: hyp.commits.clone(),
                                bonus: hyp.bonus,
                                trie: hyp.trie,
                            }, true);
                        } else {
                            // `boost` tracks the current keyword path score
                            // (negative deltas refund it on divergence). A
                            // completed keyword's score is locked into
                            // `committed`, which is never refunded; `commits`
                            // records each completed node so extensions like
                            // "cats" through "cat" credit only the extra
                            // score, while a divergent step drops coverage
                            // and a following keyword scores in full.
                            let (trie, committed, boost, bonus_rank, completed) =
                                emit_bonus(graph, &hyp, token);
                            let mut commits = hyp.commits.clone();
                            if completed {
                                commits.push((trie, boost));
                            }
                            let mut emissions = hyp.emissions.clone();
                            emissions.push(Emission { token, frame: t, frames: skip, logp });
                            place(Hyp {
                                emissions,
                                state: new_state.clone(),
                                score: hyp.score + logp,
                                boost,
                                committed,
                                commits,
                                bonus: bonus_rank,
                                trie,
                            }, false);
                        }
                    }
                }
                active = next_active;
                prune(&mut active, alpha);
            }
        }

        // Every hypothesis moves forward on every frame it stands on, so all of
        // them have reached the end by now.
        waiting
            .into_values()
            .flatten()
            .max_by(|a, b| a.rank(alpha).total_cmp(&b.rank(alpha)))
            .map(|best| best.emissions)
            .ok_or_else(|| TranscribeError::Inference("No decoding hypothesis left".to_string()))
    }

    fn tokens(&self, emissions: &[Emission]) -> Vec<Token> {
        const FRAME_SECS: f32 = WINDOW_SIZE * SUBSAMPLING_FACTOR as f32;
        emissions
            .iter()
            .filter_map(|e| {
                Some(Token {
                    text: self.vocab.get(e.token as usize)?.clone(),
                    t_start: FRAME_SECS * e.frame as f32,
                    t_end: FRAME_SECS * (e.frame + e.frames) as f32,
                    logp: e.logp,
                })
            })
            .collect()
    }
}

impl TimestampedResult {
    fn new(tokens: Vec<Token>) -> Self {
        let joined: String = tokens.iter().map(|t| t.text.as_str()).collect();
        let text = match &*DECODE_SPACE_RE {
            Ok(regex) => regex
                .replace_all(&joined, |caps: &regex::Captures| {
                    if caps.get(1).is_some() { " " } else { "" }
                })
                .to_string(),
            Err(_) => joined,
        };

        Self { text, tokens }
    }
}

fn log_softmax(logits: &[f32]) -> Vec<f64> {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0f64;
    for &x in logits {
        sum += ((x - max) as f64).exp();
    }
    let log_sum = sum.ln();
    logits
        .iter()
        .map(|&x| (x - max) as f64 - log_sum)
        .collect()
}

// ---- Tokens to words ----

/// Shortest word the times may describe, one feature frame.
const MIN_WORD_SECS: f32 = WINDOW_SIZE;

/// The pieces of every word. A piece starts a word when it carries the
/// word-start marker (a leading space once the vocabulary is loaded).
pub(super) fn word_groups(tokens: &[Token]) -> Vec<&[Token]> {
    let mut starts = Vec::new();
    // Numbers come as a space on its own followed by the digits.
    let mut after_space = false;
    for (i, token) in tokens.iter().enumerate() {
        let starts_word = token.text.starts_with([' ', '\u{2581}']);
        if i == 0 || (starts_word && !after_space) {
            starts.push(i);
        }
        after_space = token.text.trim_matches([' ', '\u{2581}']).is_empty();
    }
    let ends = starts.iter().skip(1).copied().chain([tokens.len()]);
    starts.iter().zip(ends).map(|(&a, b)| &tokens[a..b]).collect()
}

/// Punctuation is written after the word was spoken, often well into the pause, so it
/// does not count for the end of a word or its confidence.
pub(super) fn is_spoken(token: &Token) -> bool {
    token.text.chars().any(char::is_alphanumeric)
}

fn words_from_tokens(tokens: &[Token]) -> Vec<TranscriptionSegment> {
    word_groups(tokens)
        .iter()
        .filter_map(|group| {
            let text: String = group
                .iter()
                .map(|t| t.text.strip_prefix([' ', '\u{2581}']).unwrap_or(&t.text))
                .collect();
            let text = text.trim().to_string();
            if text.is_empty() {
                return None;
            }
            let last = group.iter().rfind(|t| is_spoken(t)).or(group.last())?;
            let start = group.first()?.t_start;
            let spoken: Vec<f64> = group.iter().filter(|t| is_spoken(t)).map(|t| t.logp).collect();
            let confidence = if spoken.is_empty() {
                group.iter().map(|t| t.logp).sum::<f64>() / group.len() as f64
            } else {
                spoken.iter().sum::<f64>() / spoken.len() as f64
            };
            Some(TranscriptionSegment {
                start,
                end: last.t_end.max(start + MIN_WORD_SECS),
                text,
                confidence: Some(confidence.exp() as f32),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, start: f32, end: f32, p: f64) -> Token {
        Token { text: text.into(), t_start: start, t_end: end, logp: p.ln() }
    }

    #[test]
    fn duration_logits_follow_the_vocabulary() {
        let logits = [0.1, 0.9, 0.2, /* durations */ 0.0, 0.1, 0.7, 0.2, 0.0];
        let (vocab, skip) = split_logits(&logits, 3);
        assert_eq!((argmax(vocab), skip), (1, 2));
        // A model without duration logits steps like a plain transducer.
        assert_eq!(split_logits(&logits[..3], 3).1, 0);
    }

    #[test]
    fn decoding_always_moves_on() {
        assert_eq!(frames_to_advance(true, 0, 0), 1);
        assert_eq!(frames_to_advance(true, 4, 0), 4);
        assert_eq!(frames_to_advance(false, 0, 1), 0);
        assert_eq!(frames_to_advance(false, 3, 1), 3);
        assert_eq!(frames_to_advance(false, 0, MAX_TOKENS_PER_STEP), 1);
    }

    #[test]
    fn a_number_is_a_word_of_its_own() {
        let words = words_from_tokens(&[
            token(" by", 0.0, 0.16, 0.9),
            token(" ", 0.24, 0.32, 0.9),
            token("2", 0.32, 0.40, 0.9),
            token("5", 0.40, 0.48, 0.9),
            token(" to", 0.56, 0.64, 0.9),
        ]);
        assert_eq!(words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["by", "25", "to"]);
        assert_eq!((words[1].start, words[1].end), (0.24, 0.48));
    }

    #[test]
    fn a_word_ends_with_its_last_spoken_piece() {
        let words = words_from_tokens(&[
            token(" ho", 0.08, 0.24, 0.9),
            token("la", 0.24, 0.40, 0.4),
            token(",", 1.20, 1.52, 0.1),
            token(" mundo", 1.60, 1.92, 0.8),
        ]);
        assert_eq!(words.len(), 2);
        assert_eq!((words[0].text.as_str(), words[0].start, words[0].end), ("hola,", 0.08, 0.40));
        assert!((words[0].confidence.unwrap() - 0.6).abs() < 1e-3, "geometric mean of 0.9 and 0.4");
        assert_eq!((words[1].start, words[1].end), (1.60, 1.92));
    }

    #[test]
    fn a_word_is_never_shorter_than_a_frame() {
        let words = words_from_tokens(&[token(" a", 0.5, 0.5, 0.9), token(" b", 0.5, 0.58, 0.9)]);
        assert!(words.iter().all(|w| w.end > w.start), "{words:?}");
    }

    #[test]
    fn punctuation_on_its_own_still_becomes_a_word() {
        let words = words_from_tokens(&[token(" ...", 0.1, 0.2, 0.5)]);
        assert_eq!(words[0].text, "...");
        assert!(words_from_tokens(&[]).is_empty());
    }
}
