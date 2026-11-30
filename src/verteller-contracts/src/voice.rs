//! A voice as plain data: whose it is, the consent beside it, and the settings the person chose.
//!
//! [`VoiceProfile`] is the record kept in a voice's `profile.json`, with the methods that need
//! nothing but the record and its folder. Where voices are stored, listed and changed is the
//! app's: this crate has no store.
//!
//! A voice is a folder named after the voice:
//!
//! ```text
//! <folder>/profile.json    the display name, the transcript and the consent record
//! <folder>/reference.wav   the recording the voice is cloned from, as it was made
//! <folder>/clean.wav       the cleaned copy, once a clean-up has been applied
//! ```
//!
//! The reference is never changed. A clean-up writes `clean.wav` from it and stores the on or off
//! choice in `profile.json`. [`VoiceProfile::voice_path`] is the file a speech model uses: the
//! cleaned copy while cleaning is on, the reference otherwise.

use crate::{Audio, DEFAULT_MODEL, Error, Result, echo};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Which noise reduction made a voice's cleaned copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// RNNoise. Small and fast on a CPU, made for speech.
    #[default]
    Rnnoise,
    /// DeepFilterNet 3, a stronger noise remover that runs as a shipped program.
    Deepfilternet,
}

impl Engine {
    /// True when the engine is linked into the app's library, which is when it needs no program of
    /// its own.
    pub fn runs_in_process(self) -> bool {
        matches!(self, Engine::Rnnoise)
    }
}

/// Who the voice belongs to and that they agreed to it being cloned.
///
/// The library does not judge the content. A store refuses a profile with an empty field
/// ([`Consent::check`]), so every voice has a name and a statement beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    /// Whose voice it is.
    pub speaker: String,
    /// What they agreed to, in their words or the app's.
    pub statement: String,
    /// When the recording was made, as the caller formats it (for example `2026-11-13T09:30:00Z`).
    pub recorded_at: String,
}

impl Consent {
    /// Whether every field of the record has something in it.
    pub fn check(&self) -> Result<()> {
        if self.speaker.trim().is_empty() {
            return Err(Error::Consent("speaker"));
        }
        if self.statement.trim().is_empty() {
            return Err(Error::Consent("statement"));
        }
        if self.recorded_at.trim().is_empty() {
            return Err(Error::Consent("recorded_at"));
        }
        Ok(())
    }
}

/// The longest display name, in characters.
pub const MAX_DISPLAY_NAME_CHARS: usize = 80;

/// The most characters a transcript takes: a few minutes of reading.
pub const MAX_TRANSCRIPT_CHARS: usize = 6000;

/// The most words a voice's list takes.
pub const MAX_WORDS: usize = 200;

/// The most characters either side of a word on the list takes.
pub const MAX_WORD_CHARS: usize = 64;

/// One entry of a voice's words list: a word the model gets wrong, and how to write it so that it
/// reads it right.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Word {
    /// The word as the script has it. Matched whole and without regard to case.
    pub from: String,
    /// What the model is given instead.
    pub say: String,
}

/// The clean-up of a voice: whether the voice is read from the cleaned copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VoiceCleanup {
    /// The voice is read from the cleaned copy. Turning this off goes back to the reference and
    /// keeps the copy.
    pub enabled: bool,
    /// The engine that made the cleaned copy. Voices cleaned before there was a choice say
    /// RNNoise, which is what made them.
    #[serde(default)]
    pub engine: Engine,
}

/// What a voice's sample reads: the text the app ships, or the voice's own transcript.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SampleSource {
    /// The short text the app ships. What a voice with no choice stored reads.
    #[default]
    Default,
    /// The voice's transcript, cut to a short sample when it is read. A voice with no transcript
    /// reads the default text instead.
    Transcript,
}

impl SampleSource {
    /// Whether this is the default, which `profile.json` leaves out.
    pub fn is_default(&self) -> bool {
        *self == SampleSource::Default
    }
}

/// What the default profile of every voice is called. A script's `{use Default}` names it, so no
/// other profile may take the name.
pub const DEFAULT_PROFILE_NAME: &str = "Default";

/// The most profiles one voice has besides its default.
pub const MAX_PROFILES: usize = 20;

/// The most extra samples (recordings besides the voice's own) one voice has.
pub const MAX_SAMPLES: usize = 8;

/// The longest profile name, in characters.
pub const MAX_PROFILE_NAME_CHARS: usize = 40;

/// What the voice's own recording is called wherever recordings are listed. No extra recording may
/// take the name.
pub const ORIGINAL_SAMPLE_NAME: &str = "Original recording";

/// The longest recording name, in characters.
pub const MAX_SAMPLE_NAME_CHARS: usize = 40;

/// The most earlier names a profile remembers, so a script written before a rename still reads.
pub const MAX_PROFILE_ALIASES: usize = 10;

/// An extra recording of a voice, kept in `samples/<id>/` of the voice's folder (`reference.wav`,
/// and `clean.wav` once a clean-up was applied). The voice's own recording is not one of these: its
/// fields are the voice's own (`transcript`, `cleanup`, `sample_seconds`, `sample_source`). The
/// voice's consent covers every sample, because they are all of the same speaker.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// `smp_` and six hex characters. It never changes.
    pub id: String,
    /// What the person calls this recording, such as `Whispered take`: unique in the voice without
    /// regard to case (see [`clean_sample_name`]). The profiles' "reads from" choice shows it.
    #[serde(default)]
    pub name: String,
    /// What this recording says, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    /// The clean-up of this recording, once one was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<VoiceCleanup>,
    /// How much of this recording the model uses, as [`VoiceProfile::sample_seconds`] does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_seconds: Option<f32>,
    /// What this sample reads, as [`VoiceProfile::sample_source`] does.
    #[serde(default, skip_serializing_if = "SampleSource::is_default")]
    pub sample_source: SampleSource,
}

/// A named way a voice is read, for a script to ask for with `{use Name}`: its own settings, and
/// the sample it clones from. The names are the person's. Every voice also has a default profile
/// that is not in the list: it is the voice's own recording and `settings`, and a script reaches it
/// with no mark or with `{use Default}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeliveryProfile {
    /// `prf_` and six hex characters. It never changes, a name does.
    pub id: String,
    /// What the person calls it, unique in the voice without regard to case.
    pub name: String,
    /// Names it had before, so a script that still uses one keeps reading it. No other profile can
    /// take one of these, so a script keeps meaning the profile it was written for. At most
    /// [`MAX_PROFILE_ALIASES`] are kept, the oldest dropped first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The extra sample this profile clones from (a [`Sample::id`]), or the voice's own recording
    /// when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// What the person changed from the model's defaults for this profile, as
    /// [`VoiceProfile::settings`] does for the default profile. It does not build on the default
    /// profile's: every profile starts from the model.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, f64>,
}

/// A profile name as it is kept: trimmed, runs of spaces made one, 1 to [`MAX_PROFILE_NAME_CHARS`] characters, no control
/// characters, none of `{ } \ :` (they belong to the script's marks), and not `Default`.
pub fn clean_profile_name(text: &str) -> Result<String> {
    let name = text.trim();
    let bad = |why: &str| Error::InvalidSetting(format!("A profile name {why}."));
    if name.is_empty() {
        return Err(bad("cannot be empty"));
    }
    if name.chars().count() > MAX_PROFILE_NAME_CHARS {
        return Err(bad(&format!(
            "is at most {MAX_PROFILE_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(|c| c.is_control() || "{}\\:".contains(c)) {
        return Err(bad("cannot hold a control character or any of { } \\ :"));
    }
    if is_default_name(name) {
        return Err(bad("cannot be Default, which is every voice's own profile"));
    }
    // Runs of spaces are one, as a script's `{use  Soft   voice}` is read.
    Ok(name
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" "))
}

/// A recording name as it is kept: trimmed, runs of spaces made one, 1 to [`MAX_SAMPLE_NAME_CHARS`]
/// characters, no control characters, and not [`ORIGINAL_SAMPLE_NAME`].
pub fn clean_sample_name(text: &str) -> Result<String> {
    let name = text.trim();
    let bad = |why: &str| Error::InvalidSetting(format!("A recording name {why}."));
    if name.is_empty() {
        return Err(bad("cannot be empty"));
    }
    if name.chars().count() > MAX_SAMPLE_NAME_CHARS {
        return Err(bad(&format!(
            "is at most {MAX_SAMPLE_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(bad("cannot hold a control character"));
    }
    let name = name
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if name.eq_ignore_ascii_case(ORIGINAL_SAMPLE_NAME) {
        return Err(bad(
            "cannot be Original recording, which is the voice's own",
        ));
    }
    Ok(name)
}

/// Whether `name` is the default profile's name, without regard to case.
pub fn is_default_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(DEFAULT_PROFILE_NAME)
}

/// A stored voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceProfile {
    /// The profile's name, also its folder name. It is an id: it never changes and only holds
    /// letters, digits, `-` and `_`.
    pub name: String,
    /// What the person calls the voice, for example `Office mic`. Voices stored before this
    /// existed have none and show their name instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// What the reference recording says, when it is known. Some models do better with it.
    pub transcript: Option<String>,
    /// Whose voice it is and that they agreed.
    pub consent: Consent,
    /// The clean-up, once one was applied. Voices stored before clean-up existed have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<VoiceCleanup>,
    /// Who the voice belongs to, as an id the app gives a person. The library only stores it.
    /// Voices stored before there were people have none, and so does any voice of the person who
    /// owns the install, so `None` reads as that person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The speech model this voice is made for, by its id in the app's model registry. Voiceovers in this
    /// voice use it. Voices stored before there was a choice have none stored and read as
    /// [`DEFAULT_MODEL`].
    #[serde(default = "default_model")]
    pub model: String,
    /// What the person changed from the model's defaults, by the keys of the model's settings in
    /// the app's model registry, so a setting left alone keeps following the model. Empty for a voice that
    /// has none stored.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, f64>,
    /// How much of the recording the model uses, in seconds from its start, or the whole of it when
    /// there is none. A recording shorter than this is used whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_seconds: Option<f32>,
    /// What the voice's sample reads. Voices stored before there was a choice read the default text.
    #[serde(default, skip_serializing_if = "SampleSource::is_default")]
    pub sample_source: SampleSource,
    /// Words the model should be given written another way, applied to the script right before it is
    /// read ([`VoiceProfile::spoken_text`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    /// When a voiceover or an audition last started reading in this voice, as RFC 3339. Left out
    /// for a voice that was never used, and for voices stored before this existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    /// Extra recordings of the voice, for profiles to clone from. Empty for a voice that has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<Sample>,
    /// The voice's named profiles besides the default one ([`DeliveryProfile`]). Empty for a voice
    /// that has none, which then has only its default profile, so a voice stored before profiles
    /// existed reads as it always did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<DeliveryProfile>,
    /// The profile's folder. Set when the profile is loaded or created.
    #[serde(skip)]
    pub dir: PathBuf,
    /// Where the recording a model reads is kept, when it is not `dir`: the folder of an extra
    /// sample, set by [`VoiceProfile::for_profile`]. Never stored.
    #[serde(skip)]
    pub audio_dir: Option<PathBuf>,
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

impl VoiceProfile {
    /// The name to show a person: the display name, or the id when there is none.
    pub fn shown_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// The script text as the model is given it: the words list applied, each entry matched whole
    /// and without regard to case, the longest first. Nothing is copied when no entry matches.
    pub fn spoken_text<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        if self.words.is_empty() {
            return std::borrow::Cow::Borrowed(text);
        }
        let mut words: Vec<&Word> = self.words.iter().collect();
        words.sort_by_key(|w| std::cmp::Reverse(w.from.chars().count()));
        let mut out = String::with_capacity(text.len());
        let (mut changed, mut after_letter, mut i) = (false, false, 0);
        while i < text.len() {
            let rest = &text[i..];
            let hit = if after_letter {
                None
            } else {
                words.iter().find_map(|w| {
                    let len = match_ignoring_case(rest, &w.from)?;
                    let next = rest[len..].chars().next();
                    next.is_none_or(|c| !c.is_alphanumeric())
                        .then_some((len, w.say.as_str()))
                })
            };
            if let Some((len, say)) = hit {
                out.push_str(say);
                i += len;
                changed = true;
                after_letter = false;
            } else {
                let c = rest.chars().next().expect("not at the end");
                out.push(c);
                i += c.len_utf8();
                after_letter = c.is_alphanumeric();
            }
        }
        if changed {
            std::borrow::Cow::Owned(out)
        } else {
            std::borrow::Cow::Borrowed(text)
        }
    }

    /// The folder the recording a model reads is in: the voice's own folder, or the folder of an
    /// extra sample for the voice [`VoiceProfile::for_profile`] gives.
    pub fn audio_dir(&self) -> &Path {
        self.audio_dir.as_deref().unwrap_or(&self.dir)
    }

    /// The folder of the extra sample `id`, whether or not it exists yet.
    pub fn sample_dir(&self, id: &str) -> PathBuf {
        self.dir.join("samples").join(id)
    }

    /// The extra sample with this id.
    pub fn sample(&self, id: &str) -> Option<&Sample> {
        self.samples.iter().find(|s| s.id == id)
    }

    /// The extra sample called `name`, without regard to case.
    pub fn sample_named(&self, name: &str) -> Option<&Sample> {
        let name = name.trim();
        self.samples
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Whether another extra sample than `except` (an id) already has this name. `name` is a name
    /// as [`clean_sample_name`] keeps it.
    pub fn sample_name_taken(&self, name: &str, except: Option<&str>) -> bool {
        self.samples
            .iter()
            .any(|s| Some(s.id.as_str()) != except && s.name.eq_ignore_ascii_case(name))
    }

    /// Whether a profile clones from the extra sample `id`.
    pub fn sample_in_use(&self, id: &str) -> bool {
        self.profiles
            .iter()
            .any(|p| p.sample.as_deref() == Some(id))
    }

    /// The profile a script's `{use name}` means, by its name or a name it had before, without
    /// regard to case. A current name wins over another profile's earlier one. `Default` is not a
    /// profile in the list: [`VoiceProfile::for_profile`] answers it.
    pub fn profile_named(&self, name: &str) -> Option<&DeliveryProfile> {
        let name = name.trim();
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                self.profiles
                    .iter()
                    .find(|p| p.aliases.iter().any(|a| a.eq_ignore_ascii_case(name)))
            })
    }

    /// The voice as it is read for the profile a script names: `None` or `Default` is the voice
    /// itself, and a named profile is the voice with that profile's settings and the sample it
    /// clones from laid over it (the transcript, clean-up, sample length and sample source of an
    /// extra sample, and where its recording is kept). Everything else, the model, the words list
    /// and the consent, is the voice's. Fails with [`Error::DeliveryProfileNotFound`] for a name no
    /// profile has, or [`Error::SampleNotFound`] when the profile's sample is gone.
    pub fn for_profile(&self, name: Option<&str>) -> Result<VoiceProfile> {
        let Some(name) = name.filter(|n| !is_default_name(n)) else {
            return Ok(self.clone());
        };
        let profile = self
            .profile_named(name)
            .ok_or_else(|| Error::DeliveryProfileNotFound(echo(name)))?;
        let mut voice = self.clone();
        voice.settings = profile.settings.clone();
        if let Some(id) = profile.sample.as_deref() {
            let sample = self
                .sample(id)
                .ok_or_else(|| Error::SampleNotFound(echo(id)))?;
            voice.transcript = sample.transcript.clone();
            voice.cleanup = sample.cleanup;
            voice.sample_seconds = sample.sample_seconds;
            voice.sample_source = sample.sample_source;
            voice.audio_dir = Some(self.sample_dir(id));
        }
        Ok(voice)
    }

    /// Adds a profile called `name` (see [`clean_profile_name`]) that clones from the extra sample
    /// `sample`, or from the voice's own recording for `None`. Its settings start empty. The name
    /// must be free among the profiles' names and earlier names, and there are at most
    /// [`MAX_PROFILES`]. The id is made here. Returns it.
    pub fn add_profile(&mut self, name: &str, sample: Option<&str>) -> Result<String> {
        let name = clean_profile_name(name)?;
        if self.profiles.len() >= MAX_PROFILES {
            return Err(Error::InvalidSetting(format!(
                "A voice has at most {MAX_PROFILES} profiles besides its default."
            )));
        }
        if self.profile_named(&name).is_some() {
            return Err(Error::ProfileNameTaken(name));
        }
        if let Some(id) = sample
            && self.sample(id).is_none()
        {
            return Err(Error::SampleNotFound(echo(id)));
        }
        let id = crate::ids::new_id(crate::ids::PROFILE, |id| {
            self.profiles.iter().any(|p| p.id == id)
        });
        self.profiles.push(DeliveryProfile {
            id: id.clone(),
            name,
            aliases: Vec::new(),
            sample: sample.map(str::to_string),
            settings: Default::default(),
        });
        Ok(id)
    }

    /// Renames the profile `id`. The name it had is kept as an earlier name, so a script written
    /// before the change still reads it, and no other profile can take that name while this one
    /// exists (removing the profile frees its names). Fails with
    /// [`Error::DeliveryProfileNotFound`] for an id the voice does not have and
    /// [`Error::ProfileNameTaken`] when another profile has, or had, the new name.
    pub fn rename_profile(&mut self, id: &str, new_name: &str) -> Result<()> {
        let new_name = clean_profile_name(new_name)?;
        let at = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| Error::DeliveryProfileNotFound(echo(id)))?;
        // A name another profile has, or had, is taken: a script written for that profile must not
        // start reading another one. Its own earlier names are free to take back.
        if self
            .profile_named(&new_name)
            .is_some_and(|p| p.id != self.profiles[at].id)
        {
            return Err(Error::ProfileNameTaken(new_name));
        }
        if self.profiles[at].name == new_name {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.profiles[at].name, new_name.clone());
        let aliases = &mut self.profiles[at].aliases;
        aliases.retain(|a| !a.eq_ignore_ascii_case(&new_name));
        if !old.eq_ignore_ascii_case(&new_name)
            && !aliases.iter().any(|a| a.eq_ignore_ascii_case(&old))
        {
            aliases.push(old);
            if aliases.len() > MAX_PROFILE_ALIASES {
                aliases.remove(0);
            }
        }
        Ok(())
    }

    /// Removes the profile `id`. Fails with [`Error::DeliveryProfileNotFound`].
    pub fn remove_profile(&mut self, id: &str) -> Result<()> {
        let at = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| Error::DeliveryProfileNotFound(echo(id)))?;
        self.profiles.remove(at);
        Ok(())
    }

    /// Checks the profiles and samples as a whole, for a record read from a package or from disk:
    /// the counts, the ids, the names (valid, and unique without regard to case) and that every
    /// profile's sample exists.
    pub fn check_profiles(&self) -> Result<()> {
        let bad = |what: String| Err(Error::InvalidSetting(what));
        if self.profiles.len() > MAX_PROFILES {
            return bad(format!("A voice has at most {MAX_PROFILES} profiles."));
        }
        if self.samples.len() > MAX_SAMPLES {
            return bad(format!("A voice has at most {MAX_SAMPLES} extra samples."));
        }
        for (i, s) in self.samples.iter().enumerate() {
            if !crate::ids::is_kind(&s.id, crate::ids::SAMPLE)
                || self.samples[..i].iter().any(|o| o.id == s.id)
            {
                return bad(format!(
                    "The sample id {:?} is not valid or is used twice.",
                    echo(&s.id)
                ));
            }
            let name = clean_sample_name(&s.name)?;
            if self.samples[..i]
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(&name))
            {
                return bad(format!("Two recordings are called {:?}.", echo(&name)));
            }
        }
        let mut names: Vec<String> = Vec::new();
        for (i, p) in self.profiles.iter().enumerate() {
            if !crate::ids::is_kind(&p.id, crate::ids::PROFILE)
                || self.profiles[..i].iter().any(|o| o.id == p.id)
            {
                return bad(format!(
                    "The profile id {:?} is not valid or is used twice.",
                    echo(&p.id)
                ));
            }
            let name = clean_profile_name(&p.name)?;
            if names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                return bad(format!("Two profiles are called {:?}.", echo(&name)));
            }
            names.push(name);
            if let Some(id) = p.sample.as_deref()
                && self.sample(id).is_none()
            {
                return bad(format!(
                    "The profile {:?} uses a sample that is not there.",
                    echo(&p.name)
                ));
            }
        }
        Ok(())
    }

    /// Records that a reading started in this voice at `at` (RFC 3339). It rereads the stored
    /// profile and changes only this field, so a setting changed since this copy was loaded is not
    /// written back over. Fails when the voice is gone.
    pub fn mark_used(&self, at: &str) -> Result<()> {
        let mut stored = read_profile(&self.dir)?;
        stored.last_used_at = Some(at.to_string());
        write_profile(&stored)
    }

    /// Whether the model reads only the start of the recording (the sample length is shorter than
    /// the recording). Then the transcript, which is of the whole recording, no longer matches
    /// what the model hears.
    pub fn sample_is_trimmed(&self) -> bool {
        let Some(seconds) = self.sample_seconds else {
            return false;
        };
        hound::WavReader::open(self.voice_path())
            .map(|r| r.duration() as f32 / r.spec().sample_rate.max(1) as f32 > seconds)
            .unwrap_or(false)
    }

    /// The transcript to give a model that clones better with the text of the recording, or
    /// `None` when there is none or it no longer matches the audio the model reads.
    pub fn transcript_for_model(&self) -> Option<&str> {
        self.transcript
            .as_deref()
            .filter(|t| !t.trim().is_empty() && !self.sample_is_trimmed())
    }

    /// The file a speech model reads for this voice: [`VoiceProfile::voice_path`], or when the
    /// voice uses only part of its recording, a copy of the first seconds of it
    /// (`sample-<ms>ms-<source>.wav` in the voice folder), made when it is first needed and again
    /// when the recording it comes from is newer.
    pub fn sample_file(&self) -> Result<PathBuf> {
        let source = self.voice_path();
        let Some(seconds) = self.sample_seconds else {
            return Ok(source);
        };
        let reader = hound::WavReader::open(&source).map_err(Error::from)?;
        let length = reader.duration() as f32 / reader.spec().sample_rate.max(1) as f32;
        drop(reader);
        if length <= seconds {
            return Ok(source);
        }
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("voice");
        let name = format!("sample-{}ms-{stem}.wav", (seconds * 1000.0).round() as u64);
        let target = self.audio_dir().join(&name);
        let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified());
        let fresh = matches!((modified(&target), modified(&source)), (Ok(t), Ok(s)) if t >= s);
        if !fresh {
            for entry in fs::read_dir(self.audio_dir())?.filter_map(|e| e.ok()) {
                let other = entry.file_name().to_string_lossy().into_owned();
                if other.starts_with("sample-") && other.ends_with(".wav") {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let audio = Audio::read_wav(&source)?;
            let keep = ((seconds * audio.sample_rate as f32) as usize).min(audio.samples.len());
            let part = self.audio_dir().join(format!("{name}.part"));
            let trimmed = Audio {
                samples: audio.samples[..keep].to_vec(),
                sample_rate: audio.sample_rate,
            };
            let written = trimmed
                .write_wav(&part)
                .and_then(|()| fs::rename(&part, &target).map_err(Error::from));
            if let Err(e) = written {
                let _ = fs::remove_file(&part);
                return Err(e);
            }
            keep_private(self.audio_dir())?;
        }
        Ok(target)
    }

    /// The reference recording, as it was made.
    pub fn reference_path(&self) -> PathBuf {
        self.audio_dir().join("reference.wav")
    }

    /// The cleaned copy. It exists once a clean-up was applied, also while cleaning is off.
    pub fn clean_path(&self) -> PathBuf {
        self.audio_dir().join("clean.wav")
    }

    /// The recording a speech model reads the voice from: the cleaned copy when cleaning is on and
    /// the copy exists, the reference otherwise.
    pub fn voice_path(&self) -> PathBuf {
        match self.cleanup {
            Some(c) if c.enabled && self.clean_path().is_file() => self.clean_path(),
            _ => self.reference_path(),
        }
    }
}

/// Reads `profile.json` from a voice's folder. The folder's name is the voice's name when the file
/// is missing, which is [`Error::ProfileNotFound`].
pub fn read_profile(dir: &Path) -> Result<VoiceProfile> {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let bytes = match fs::read(dir.join("profile.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::ProfileNotFound(name));
        }
        Err(e) => return Err(e.into()),
    };
    let mut profile: VoiceProfile = serde_json::from_slice(&bytes)?;
    profile.dir = dir.to_path_buf();
    Ok(profile)
}

/// Writes `profile.json` into the voice's folder as a whole file or not at all.
pub fn write_profile(profile: &VoiceProfile) -> Result<()> {
    let part = profile.dir.join("profile.json.part");
    let bytes = serde_json::to_vec_pretty(profile)?;
    if let Err(e) =
        fs::write(&part, bytes).and_then(|()| fs::rename(&part, profile.dir.join("profile.json")))
    {
        let _ = fs::remove_file(&part);
        return Err(e.into());
    }
    keep_private(&profile.dir)
}

/// On Unix, makes a voice's folder the user's alone (0700) and its files 0600: a recording is
/// personal. Every write of a voice ends with `profile.json`, so this runs after each one. Elsewhere
/// it does nothing, and the folder keeps the rights it inherits.
///
/// It is best effort and never fails the write: a drive that keeps no Unix rights (vfat, exFAT, a
/// CIFS share) refuses every change of them, and the voice must still be kept. The library has no
/// log; the app checks the rights of every voice when it starts and logs what it cannot change.
pub fn keep_private(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_file()) {
                    let _ = fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// How many bytes of `hay` from its start match `needle` without regard to case, or `None`.
fn match_ignoring_case(hay: &str, needle: &str) -> Option<usize> {
    let mut chars = hay.char_indices();
    let mut used = 0;
    for n in needle.chars() {
        let (at, c) = chars.next()?;
        if !c.to_lowercase().eq(n.to_lowercase()) {
            return None;
        }
        used = at + c.len_utf8();
    }
    (used > 0).then_some(used)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(dir: &Path) -> VoiceProfile {
        VoiceProfile {
            name: "a".into(),
            display_name: None,
            transcript: None,
            consent: Consent {
                speaker: "Test Speaker".into(),
                statement: "I agree to my voice being cloned.".into(),
                recorded_at: "2026-11-13T09:30:00Z".into(),
            },
            cleanup: None,
            owner: None,
            model: DEFAULT_MODEL.into(),
            settings: Default::default(),
            sample_seconds: None,
            sample_source: Default::default(),
            words: Vec::new(),
            last_used_at: None,
            samples: Vec::new(),
            profiles: Vec::new(),
            dir: dir.to_path_buf(),
            audio_dir: None,
        }
    }

    fn word(from: &str, say: &str) -> Word {
        Word {
            from: from.into(),
            say: say.into(),
        }
    }

    #[test]
    fn the_words_list_changes_whole_words_without_regard_to_case_and_longest_first() {
        let mut v = voice(Path::new("."));
        assert!(matches!(
            v.spoken_text("Hi"),
            std::borrow::Cow::Borrowed("Hi")
        ));
        v.words = vec![
            word("GIF", "jiff"),
            word("Dr. Who", "Doctor Who"),
            word("Dr.", "Doctor"),
            word("M\u{fc}ller", "Mueller"),
        ];
        assert_eq!(
            v.spoken_text("A gif, a GIF. Giffy gifs. Dr. Who met Dr. Smith and M\u{dc}LLER."),
            "A jiff, a jiff. Giffy gifs. Doctor Who met Doctor Smith and Mueller."
        );
        assert!(matches!(
            v.spoken_text("The agifted one"),
            std::borrow::Cow::Borrowed(_)
        ));
        assert_eq!(v.spoken_text("gif"), "jiff");
    }

    #[test]
    fn consent_needs_every_field() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = voice(tmp.path()).consent;
        assert!(ok.check().is_ok());
        for field in ["speaker", "statement", "recorded_at"] {
            let mut c = ok.clone();
            match field {
                "speaker" => c.speaker = " ".into(),
                "statement" => c.statement.clear(),
                _ => c.recorded_at.clear(),
            }
            assert!(matches!(c.check(), Err(Error::Consent(f)) if f == field));
        }
    }

    #[test]
    fn shown_name_is_the_display_name_or_the_id() {
        let mut v = voice(Path::new("."));
        assert_eq!(v.shown_name(), "a");
        v.display_name = Some("Office mic".into());
        assert_eq!(v.shown_name(), "Office mic");
    }

    #[test]
    fn the_sample_source_is_left_out_when_it_is_the_default_and_kept_otherwise() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a");
        fs::create_dir(&dir).unwrap();
        let mut v = voice(&dir);
        write_profile(&v).unwrap();
        let text = fs::read_to_string(dir.join("profile.json")).unwrap();
        assert!(!text.contains("sample_source"));
        assert_eq!(
            read_profile(&dir).unwrap().sample_source,
            SampleSource::Default
        );
        v.sample_source = SampleSource::Transcript;
        write_profile(&v).unwrap();
        let text = fs::read_to_string(dir.join("profile.json")).unwrap();
        assert!(text.contains(r#""sample_source": "transcript""#), "{text}");
        assert_eq!(read_profile(&dir).unwrap(), v);
    }

    #[test]
    fn a_profile_round_trips_and_a_missing_one_is_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a");
        fs::create_dir(&dir).unwrap();
        assert!(matches!(read_profile(&dir), Err(Error::ProfileNotFound(n)) if n == "a"));
        let mut v = voice(&dir);
        v.transcript = Some("Hello there.".into());
        write_profile(&v).unwrap();
        // Nothing extra is written for fields a voice does not have, and the part file is gone.
        let text = fs::read_to_string(dir.join("profile.json")).unwrap();
        assert!(!text.contains("last_used_at") && !text.contains("display_name"));
        assert!(!dir.join("profile.json.part").exists());
        assert_eq!(read_profile(&dir).unwrap(), v);
    }

    #[test]
    fn the_time_a_voice_was_last_used_is_kept_without_touching_anything_else() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a");
        fs::create_dir(&dir).unwrap();
        let v = voice(&dir);
        write_profile(&v).unwrap();
        // A copy loaded before a change must not write that change back.
        let stale = read_profile(&dir).unwrap();
        let mut changed = v.clone();
        changed.transcript = Some("Hello there.".into());
        write_profile(&changed).unwrap();
        stale.mark_used("2026-11-19T10:00:00Z").unwrap();
        let now = read_profile(&dir).unwrap();
        assert_eq!(now.last_used_at.as_deref(), Some("2026-11-19T10:00:00Z"));
        assert_eq!(now.transcript.as_deref(), Some("Hello there."));
        // A voice that is gone is an error and nothing is written.
        fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(
            stale.mark_used("2026-11-19T11:00:00Z"),
            Err(Error::ProfileNotFound(_))
        ));
        assert!(!dir.exists());
    }

    #[test]
    fn the_voice_is_read_from_the_cleaned_copy_only_while_cleaning_is_on() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        assert_eq!(v.voice_path(), v.reference_path());
        v.cleanup = Some(VoiceCleanup {
            enabled: true,
            engine: Engine::Rnnoise,
        });
        // No copy yet: still the reference.
        assert_eq!(v.voice_path(), v.reference_path());
        fs::write(v.clean_path(), b"x").unwrap();
        assert_eq!(v.voice_path(), v.clean_path());
        v.cleanup = Some(VoiceCleanup {
            enabled: false,
            engine: Engine::Rnnoise,
        });
        assert_eq!(v.voice_path(), v.reference_path());
    }

    fn with_sample(v: &mut VoiceProfile) -> String {
        let id = crate::ids::new_id(crate::ids::SAMPLE, |_| false);
        v.samples.push(Sample {
            id: id.clone(),
            name: "Other take".into(),
            transcript: Some("Other.".into()),
            sample_seconds: Some(3.0),
            ..Sample::default()
        });
        id
    }

    #[test]
    fn recording_names_are_cleaned_found_without_case_and_must_be_unique_as_a_whole() {
        assert_eq!(
            clean_sample_name("  Whispered   take ").unwrap(),
            "Whispered take"
        );
        for bad in ["", "  ", "original RECORDING", "a\nb"] {
            assert!(
                matches!(clean_sample_name(bad), Err(Error::InvalidSetting(_))),
                "{bad:?}"
            );
        }
        assert!(clean_sample_name(&"x".repeat(MAX_SAMPLE_NAME_CHARS + 1)).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        with_sample(&mut v);
        assert!(v.sample_named("OTHER take").is_some());
        assert!(v.sample_name_taken("other TAKE", None));
        let id = v.samples[0].id.clone();
        assert!(!v.sample_name_taken("other take", Some(&id)));
        v.check_profiles().unwrap();
        // A second recording with the same name, or none, is refused as a whole.
        let mut twin = v.clone();
        let mut again = twin.samples[0].clone();
        again.id = crate::ids::new_id(crate::ids::SAMPLE, |i| i == id);
        twin.samples.push(again);
        assert!(twin.check_profiles().is_err());
        v.samples[0].name = String::new();
        assert!(v.check_profiles().is_err());
    }

    #[test]
    fn a_voice_with_no_profiles_is_stored_and_read_as_it_always_was() {
        let tmp = tempfile::tempdir().unwrap();
        let v = voice(tmp.path());
        write_profile(&v).unwrap();
        let text = fs::read_to_string(tmp.path().join("profile.json")).unwrap();
        assert!(
            !text.contains("profiles") && !text.contains("samples"),
            "{text}"
        );
        // A file with neither field, as every voice stored before profiles was.
        let read: VoiceProfile = serde_json::from_str(&text).unwrap();
        assert!(read.profiles.is_empty() && read.samples.is_empty());
        let same = v.for_profile(None).unwrap();
        assert_eq!(same, v);
        assert_eq!(v.for_profile(Some("default")).unwrap(), v);
    }

    #[test]
    fn profiles_are_added_found_by_name_and_refuse_a_taken_or_bad_name() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let id = v.add_profile("  Angry ", None).unwrap();
        assert!(crate::ids::is_kind(&id, crate::ids::PROFILE));
        assert_eq!(v.profile_named("angry").unwrap().id, id);
        assert_eq!(clean_profile_name("Soft   voice ").unwrap(), "Soft voice");
        assert!(matches!(
            v.add_profile("ANGRY", None),
            Err(Error::ProfileNameTaken(_))
        ));
        for bad in [
            "", "   ", "Default", "default", "a{b", "a}b", "a\\b", "a:b", "a\nb",
        ] {
            assert!(
                matches!(v.add_profile(bad, None), Err(Error::InvalidSetting(_))),
                "{bad:?}"
            );
        }
        assert!(
            v.add_profile(&"x".repeat(MAX_PROFILE_NAME_CHARS + 1), None)
                .is_err()
        );
        assert!(matches!(
            v.add_profile("Sad", Some("smp_000000")),
            Err(Error::SampleNotFound(_))
        ));
        v.check_profiles().unwrap();
    }

    #[test]
    fn a_voice_has_at_most_so_many_profiles() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        for i in 0..MAX_PROFILES {
            v.add_profile(&format!("P{i}"), None).unwrap();
        }
        assert!(v.add_profile("One more", None).is_err());
    }

    #[test]
    fn a_renamed_profile_still_answers_to_its_old_name_until_another_takes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let id = v.add_profile("Dramatic", None).unwrap();
        v.rename_profile(&id, "Intense").unwrap();
        assert_eq!(v.profile_named("Dramatic").unwrap().id, id);
        assert_eq!(v.profile_named("intense").unwrap().id, id);
        // No other profile can take the old name while the renamed one exists, by add or rename.
        let other = v.add_profile("Quiet", None).unwrap();
        assert!(matches!(
            v.add_profile("Dramatic", None),
            Err(Error::ProfileNameTaken(_))
        ));
        assert!(matches!(
            v.rename_profile(&other, "Dramatic"),
            Err(Error::ProfileNameTaken(_))
        ));
        // The renamed one can take its old name back, and then it is current again.
        v.rename_profile(&id, "Dramatic").unwrap();
        assert!(v.profiles.iter().find(|p| p.id == id).unwrap().aliases == ["Intense"]);
        v.remove_profile(&id).unwrap();
        assert!(v.profile_named("Dramatic").is_none());
        let again = v.add_profile("Dramatic", None).unwrap();
        assert_eq!(v.profile_named("Dramatic").unwrap().id, again);
        // A rename to a name that is another profile's current name is refused.
        assert!(matches!(
            v.rename_profile(&again, "quiet"),
            Err(Error::ProfileNameTaken(_))
        ));
        assert!(matches!(
            v.rename_profile("prf_ffffff", "X"),
            Err(Error::DeliveryProfileNotFound(_))
        ));
    }

    #[test]
    fn a_profile_that_was_removed_is_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let id = v.add_profile("Angry", None).unwrap();
        v.remove_profile(&id).unwrap();
        assert!(matches!(
            v.for_profile(Some("Angry")),
            Err(Error::DeliveryProfileNotFound(_))
        ));
        assert!(matches!(
            v.remove_profile(&id),
            Err(Error::DeliveryProfileNotFound(_))
        ));
    }

    #[test]
    fn a_profile_is_read_with_its_own_settings_and_the_sample_it_clones_from() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        v.settings.insert("temperature".into(), 0.5);
        v.transcript = Some("Own.".into());
        let sample = with_sample(&mut v);
        let same = v.add_profile("Same sample", None).unwrap();
        let other = v.add_profile("Other sample", Some(&sample)).unwrap();
        v.profiles
            .iter_mut()
            .find(|p| p.id == same)
            .unwrap()
            .settings
            .insert("temperature".into(), 1.2);
        // The same sample: the voice's recording, the profile's own settings, not the default's.
        let a = v.for_profile(Some("Same sample")).unwrap();
        assert_eq!(a.settings["temperature"], 1.2);
        assert_eq!(a.reference_path(), v.reference_path());
        assert_eq!(a.transcript.as_deref(), Some("Own."));
        // Another sample: its folder, transcript and length; the voice's own folder stays.
        let b = v.for_profile(Some("other sample")).unwrap();
        assert!(b.settings.is_empty());
        assert_eq!(
            b.reference_path(),
            tmp.path()
                .join("samples")
                .join(&sample)
                .join("reference.wav")
        );
        assert_eq!(b.transcript.as_deref(), Some("Other."));
        assert_eq!(b.sample_seconds, Some(3.0));
        assert_eq!(b.dir, v.dir);
        assert_eq!(
            (b.name.as_str(), b.model.as_str()),
            (v.name.as_str(), v.model.as_str())
        );
        // The default profile is still the voice itself.
        assert_eq!(v.for_profile(None).unwrap().settings["temperature"], 0.5);
        assert!(v.sample_in_use(&sample) && !v.sample_in_use("smp_ffffff"));
        let _ = other;
    }

    #[test]
    fn an_extra_samples_trimmed_copy_is_kept_in_its_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let sample = with_sample(&mut v);
        v.add_profile("Other", Some(&sample)).unwrap();
        let dir = v.sample_dir(&sample);
        fs::create_dir_all(&dir).unwrap();
        Audio {
            samples: vec![0.1; 8_000 * 10],
            sample_rate: 8_000,
        }
        .write_wav(dir.join("reference.wav"))
        .unwrap();
        let read = v.for_profile(Some("Other")).unwrap();
        let file = read.sample_file().unwrap();
        assert_eq!(file.parent().unwrap(), dir);
        assert_eq!(Audio::read_wav(&file).unwrap().samples.len(), 3 * 8_000);
        assert!(!tmp.path().join(file.file_name().unwrap()).exists());
    }

    #[test]
    fn a_stored_voice_with_profiles_round_trips_and_checks_as_a_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let sample = with_sample(&mut v);
        let id = v.add_profile("Angry", Some(&sample)).unwrap();
        v.rename_profile(&id, "Furious").unwrap();
        write_profile(&v).unwrap();
        let back = read_profile(tmp.path()).unwrap();
        assert_eq!(back.profiles, v.profiles);
        assert_eq!(back.samples, v.samples);
        back.check_profiles().unwrap();
        let mut bad = back.clone();
        bad.profiles[0].sample = Some("smp_ffffff".into());
        assert!(bad.check_profiles().is_err());
        let mut twice = back.clone();
        twice.profiles.push(DeliveryProfile {
            id: "prf_aaaaaa".into(),
            name: "FURIOUS".into(),
            ..DeliveryProfile::default()
        });
        assert!(twice.check_profiles().is_err());
    }

    #[test]
    fn a_voice_has_at_most_so_many_extra_samples() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        for _ in 0..=MAX_SAMPLES {
            with_sample(&mut v);
        }
        assert!(v.check_profiles().is_err());
    }

    #[test]
    fn a_voice_can_use_only_the_start_of_its_recording() {
        let tmp = tempfile::tempdir().unwrap();
        let mut v = voice(tmp.path());
        let audio = Audio {
            samples: vec![0.1; 8_000 * 10],
            sample_rate: 8_000,
        };
        audio.write_wav(v.reference_path()).unwrap();
        // No sample length: the recording itself.
        assert_eq!(v.sample_file().unwrap(), v.reference_path());
        // Longer than the recording: still the recording.
        v.sample_seconds = Some(20.0);
        assert_eq!(v.sample_file().unwrap(), v.reference_path());
        assert!(!v.sample_is_trimmed());
        // Shorter: a copy of the first seconds.
        v.sample_seconds = Some(4.0);
        let part = v.sample_file().unwrap();
        assert_ne!(part, v.reference_path());
        assert_eq!(Audio::read_wav(&part).unwrap().samples.len(), 4 * 8_000);
        assert!(v.sample_is_trimmed());
        // A transcript of the whole recording is no longer what the model hears.
        v.transcript = Some("Hello.".into());
        assert_eq!(v.transcript_for_model(), None);
        v.sample_seconds = None;
        assert_eq!(v.transcript_for_model(), Some("Hello."));
    }
}
