use std::process::Command;

use super::tts::{Speaker, TtsConfig};

#[allow(dead_code)]
fn send_to_model() -> Result<(), Box<dyn std::error::Error>> {
    let prompt = "Say hello in one short sentence.";

    let out = Command::new("claude")
        .args(["-p", prompt, "--output-format", "json"])
        .env_remove("ANTHROPIC_API_KEY") // use your plan, not API billing
        .output()?;

    let json: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let reply = json["result"].as_str().unwrap_or("No reply");

    if json["is_error"].as_bool().unwrap_or(false) {
        return Err(reply.into());
    }
    println!("{reply}");
    let speaker = Speaker::new(TtsConfig::default())?;
    speaker.say(reply);
    speaker.drain();
    Ok(())
}
