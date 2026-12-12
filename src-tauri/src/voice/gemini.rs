//! Gemini: optional cloud speech-to-text and text-to-speech, off by default. The audio leaves this PC, so it needs the
//! typed consent (`/voz nube acepto`) and a key in `GEMINI_API_KEY`; no account, keyring or subscription is read (S8).

use std::time::Duration;

use super::wav::{self, Pcm};

/// The Gemini API root.
pub(crate) const BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Model for transcription. UNVERIFIED: not checked against the live API (no key was authorized); may need updating.
pub(crate) const STT_MODEL: &str = "gemini-2.5-flash";
/// Model for speech synthesis. UNVERIFIED: not checked against the live API; may need updating.
pub(crate) const TTS_MODEL: &str = "gemini-2.5-flash-preview-tts";
/// Prebuilt voice of the synthesis. UNVERIFIED: voices are language-neutral and read Spanish text.
pub(crate) const TTS_VOICE: &str = "Kore";
/// Sample rate of the PCM the TTS models return.
const TTS_RATE: u32 = 24_000;
/// What the transcription asks for.
const STT_PROMPT: &str = "Transcribe literalmente este audio en español. Responde solo con el texto.";

/// A cloud client; holds the key, which is only ever sent as a header.
pub(crate) struct Gemini {
    base: String,
    api_key: String,
}

impl Gemini {
    /// Enabled only with the user's consent and a non-empty `GEMINI_API_KEY`.
    pub(crate) fn from_env(consent: bool) -> Result<Self, String> {
        Self::from_lookup(consent, |name| std::env::var(name).ok())
    }

    /// Like `from_env` with the environment given as a function.
    pub(crate) fn from_lookup(consent: bool, env: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        if !consent {
            return Err("La voz en la nube envía tu audio a Google y está apagada. Autorízalo con /voz nube acepto.".to_owned());
        }
        match env("GEMINI_API_KEY").map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()) {
            Some(key) => Ok(Self::with_base(BASE_URL, &key)),
            None => Err("Falta la variable de entorno GEMINI_API_KEY con tu clave de la API de Gemini; sin ella la nube no se activa.".to_owned()),
        }
    }

    /// A client against another server (tests).
    pub(crate) fn with_base(base: &str, key: &str) -> Self {
        Self { base: base.trim_end_matches('/').to_owned(), api_key: key.to_owned() }
    }

    /// The Spanish text of `wav`.
    pub(crate) fn transcribe(&self, wav: &[u8]) -> Result<String, String> {
        let body = serde_json::json!({ "contents": [{ "parts": [
            { "text": STT_PROMPT },
            { "inline_data": { "mime_type": "audio/wav", "data": wav::base64(wav) } },
        ] }] });
        let reply = self.generate(STT_MODEL, &body)?;
        let text = reply["candidates"][0]["content"]["parts"].as_array().into_iter().flatten()
            .filter_map(|p| p["text"].as_str()).collect::<String>();
        let text = text.trim();
        if text.is_empty() { Err("Gemini no devolvió texto.".to_owned()) } else { Ok(text.to_owned()) }
    }

    /// The WAV of `text` spoken by the cloud voice.
    pub(crate) fn synthesize(&self, text: &str) -> Result<Vec<u8>, String> {
        let body = serde_json::json!({
            "contents": [{ "parts": [{ "text": text }] }],
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": TTS_VOICE } } },
            },
        });
        let reply = self.generate(TTS_MODEL, &body)?;
        let part = &reply["candidates"][0]["content"]["parts"][0];
        let data = part["inlineData"]["data"].as_str().or_else(|| part["inline_data"]["data"].as_str()).ok_or("Gemini no devolvió audio.")?;
        let raw = wav::unbase64(data).map_err(|e| format!("audio de Gemini no válido: {e}"))?;
        let samples = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        Ok(wav::encode(&Pcm { rate: TTS_RATE, channels: 1, samples }))
    }

    /// POSTs `body` to `model`'s generateContent; the credential travels only in the `x-goog-api-key` header.
    fn generate(&self, model: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
        let response = ureq::post(&format!("{}/models/{model}:generateContent", self.base))
            .timeout(Duration::from_secs(60))
            .set("x-goog-api-key", &self.api_key)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string());
        match response {
            Ok(r) => r.into_string().map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())).map_err(|e| format!("respuesta no válida de Gemini: {e}")),
            Err(ureq::Error::Status(code, r)) => {
                let detail = r.into_string().ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["error"]["message"].as_str().map(str::to_owned)).unwrap_or_default();
                Err(format!("Gemini respondió {code}: {detail}"))
            }
            // The transport error names the host, never the headers.
            Err(e) => Err(format!("no pude hablar con Gemini: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Seen = (String, Vec<(String, String)>, serde_json::Value);

    fn pcm_wav() -> Vec<u8> {
        wav::encode(&Pcm { rate: 16000, channels: 1, samples: vec![1, 2, 3, 4] })
    }

    /// Serves one request and answers `reply`; yields the url and (path, headers, body json) it received.
    fn fake(reply: String) -> (String, std::thread::JoinHandle<Seen>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr().to_ip().unwrap());
        let handle = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let path = req.url().to_owned();
            let headers = req.headers().iter().map(|h| (h.field.to_string().to_lowercase(), h.value.to_string())).collect();
            let mut body = String::new();
            std::io::Read::read_to_string(req.as_reader(), &mut body).unwrap();
            req.respond(tiny_http::Response::from_string(reply)).unwrap();
            (path, headers, serde_json::from_str(&body).unwrap())
        });
        (url, handle)
    }

    #[test]
    fn disabled_without_consent_or_key() {
        let key = |_: &str| Some("secret".to_owned());
        let err = Gemini::from_lookup(false, key).err().unwrap();
        assert!(err.contains("/voz nube acepto"), "{err}");
        let err = Gemini::from_lookup(true, |_| None).err().unwrap();
        assert!(err.contains("GEMINI_API_KEY"), "{err}");
        assert!(Gemini::from_lookup(true, |_| Some("  ".to_owned())).is_err());
        assert!(Gemini::from_lookup(true, |name| (name == "GEMINI_API_KEY").then(|| "k".to_owned())).is_ok());
    }

    #[test]
    fn transcribe_sends_inline_audio_with_the_key_in_a_header() {
        let (url, handle) = fake(r#"{"candidates":[{"content":{"parts":[{"text":" Hola Diego. "}]}}]}"#.to_owned());
        let text = Gemini::with_base(&url, "k-123").transcribe(&pcm_wav()).unwrap();
        assert_eq!(text, "Hola Diego.");
        let (path, headers, body) = handle.join().unwrap();
        assert_eq!(path, format!("/models/{STT_MODEL}:generateContent"));
        assert!(headers.contains(&("x-goog-api-key".to_owned(), "k-123".to_owned())));
        assert!(!path.contains("k-123"));
        let parts = &body["contents"][0]["parts"];
        assert_eq!(parts[0]["text"], STT_PROMPT);
        assert_eq!(parts[1]["inline_data"]["mime_type"], "audio/wav");
        assert_eq!(parts[1]["inline_data"]["data"], wav::base64(&pcm_wav()));
    }

    #[test]
    fn synthesize_decodes_inline_pcm_into_a_wav() {
        let raw: Vec<u8> = [100i16, -200, 300].iter().flat_map(|s| s.to_le_bytes()).collect();
        let reply = format!(r#"{{"candidates":[{{"content":{{"parts":[{{"inlineData":{{"mimeType":"audio/L16;rate=24000","data":"{}"}}}}]}}}}]}}"#, wav::base64(&raw));
        let (url, handle) = fake(reply);
        let bytes = Gemini::with_base(&url, "k-123").synthesize("Hola").unwrap();
        let pcm = wav::decode(&bytes).unwrap();
        assert_eq!((pcm.rate, pcm.channels, pcm.samples), (24000, 1, vec![100, -200, 300]));
        let (path, headers, body) = handle.join().unwrap();
        assert_eq!(path, format!("/models/{TTS_MODEL}:generateContent"));
        assert!(headers.contains(&("x-goog-api-key".to_owned(), "k-123".to_owned())));
        assert_eq!(body["contents"][0]["parts"][0]["text"], "Hola");
        assert_eq!(body["generationConfig"]["responseModalities"][0], "AUDIO");
        assert_eq!(body["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"], TTS_VOICE);
    }

    #[test]
    fn api_errors_do_not_leak_the_key() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr().to_ip().unwrap());
        let handle = std::thread::spawn(move || {
            let req = server.recv().unwrap();
            req.respond(tiny_http::Response::from_string(r#"{"error":{"message":"API key not valid"}}"#).with_status_code(400)).unwrap();
        });
        let err = Gemini::with_base(&url, "k-123").transcribe(&pcm_wav()).unwrap_err();
        handle.join().unwrap();
        assert!(err.contains("400") && err.contains("API key not valid"), "{err}");
        assert!(!err.contains("k-123"));
    }
}
