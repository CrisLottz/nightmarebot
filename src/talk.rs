//! Tells a voice from music, a fan or a TV's jingle: Silero VAD, a tiny model (`vad/`, MIT) that
//! runs in-process with tract. By loudness alone a voice as loud as the music is not told from it.
//!
//! It hears 32 ms at a time at 16 kHz, and nothing it hears is kept.

use std::sync::{Arc, OnceLock};

use anyhow::Result;
use log::warn;
use tract_onnx::prelude::*;

use crate::audio::Resampler;

const MODEL: &[u8] = include_bytes!("../vad/silero_vad_v6.onnx");
/// Samples the model takes at once (32 ms at 16 kHz), and those before them it also sees.
const CHUNK: usize = 512;
const CONTEXT: usize = 64;
/// What it remembers between one piece and the next: two of these.
const MEMORY: [usize; 3] = [1, 1, 128];
/// How sure the model must be that somebody talks for speech to begin, and to go on.
const BEGINS: f32 = 0.5;
const GOES_ON: f32 = 0.35;

/// The model, loaded the first time it is asked for; `None` when it cannot be.
fn model() -> Option<&'static Arc<TypedRunnableModel>> {
    static LOADED: OnceLock<Option<Arc<TypedRunnableModel>>> = OnceLock::new();
    LOADED
        .get_or_init(|| match load() {
            Ok(model) => Some(model),
            Err(e) => {
                warn!("the voice detector does not load, so loudness tells a voice: {e:#}");
                None
            }
        })
        .as_ref()
}

/// Loads the model ahead of the first request.
pub fn warm_up() {
    model();
}

fn load() -> Result<Arc<TypedRunnableModel>> {
    tract_onnx::onnx()
        .model_for_read(&mut std::io::Cursor::new(MODEL))?
        .with_input_fact(0, f32::fact([1, CONTEXT + CHUNK]).into())?
        .with_input_fact(1, f32::fact(MEMORY).into())?
        .with_input_fact(2, f32::fact(MEMORY).into())?
        .into_optimized()?
        .into_runnable()
}

/// Listens to one recording for a voice.
pub struct Talk {
    model: &'static Arc<TypedRunnableModel>,
    resampler: Resampler,
    /// The end of the last piece, and what came after it, at 16 kHz.
    pending: Vec<f32>,
    memory: [Tensor; 2],
    speaks: bool,
}

impl Talk {
    /// For sound at `rate`; `None` when the model does not load.
    pub fn new(rate: u32) -> Option<Self> {
        let empty = || Tensor::zero::<f32>(&MEMORY).ok();
        Some(Self {
            model: model()?,
            resampler: Resampler::new(rate),
            pending: vec![0.0; CONTEXT],
            memory: [empty()?, empty()?],
            speaks: false,
        })
    }

    /// Takes the sound that came next: whether somebody talks at its end.
    pub fn hear(&mut self, samples: &[f32]) -> Result<bool> {
        self.pending.extend(self.resampler.push(samples));
        while self.pending.len() >= CONTEXT + CHUNK {
            let sure = self.score()?;
            self.pending.drain(..CHUNK);
            self.speaks = sure >= if self.speaks { GOES_ON } else { BEGINS };
        }
        Ok(self.speaks)
    }

    fn score(&mut self) -> Result<f32> {
        let piece = &self.pending[..CONTEXT + CHUNK];
        let sound = tract_ndarray::Array2::from_shape_vec((1, piece.len()), piece.to_vec())?;
        let [h, c] = self.memory.clone();
        let mut out = self
            .model
            .run(tvec!(sound.into_tensor().into(), h.into(), c.into()))?;
        self.memory = [out.remove(1).into_tensor(), out.remove(1).into_tensor()];
        let sure = out[0].to_plain_array_view::<f32>()?;
        Ok(sure.iter().copied().next().unwrap_or(0.0))
    }
}
