//! Who makes a model, for a program that offers those of several (OpenCode): from the model's id, as
//! every client says it. The names are the makers' own, the same in every language.

/// Each maker, or place a model is reached through, by its key: how it writes its name.
const NAMES: &[(&str, &str)] = &[
    ("anthropic", "Anthropic"),
    ("deepseek", "DeepSeek"),
    ("github-copilot", "GitHub Copilot"),
    ("google", "Google"),
    ("meta", "Meta"),
    ("mistral", "Mistral"),
    ("moonshot", "Moonshot"),
    ("ollama", "Ollama"),
    ("openai", "OpenAI"),
    ("openrouter", "OpenRouter"),
    ("qwen", "Qwen"),
    ("xai", "xAI"),
    ("zai", "Z.ai"),
];

/// Other names a maker goes by, in the ids of a program that offers the models of several.
const ALSO: &[(&str, &str)] = &[
    ("alibaba", "qwen"),
    ("google-vertex", "google"),
    ("google-vertex-anthropic", "anthropic"),
    ("kimi-for-coding", "moonshot"),
    ("llama", "meta"),
    ("meta-llama", "meta"),
    ("mistralai", "mistral"),
    ("moonshotai", "moonshot"),
    ("x-ai", "xai"),
    ("z-ai", "zai"),
    ("zhipuai", "zai"),
];

/// The key and the name of what `written` stands for, itself when it is not known.
fn known(written: &str) -> (&str, &str) {
    let also = ALSO.iter().find(|(also, _)| *also == written);
    let key = also.map_or(written, |(_, key)| key);
    let name = NAMES.iter().find(|(named, _)| *named == key);
    (key, name.map_or(key, |(_, name)| name))
}

/// Who makes a model: the key its mark is under, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maker {
    pub key: String,
    /// `Mistral`; reached through another place, both: `Qwen, OpenRouter`.
    pub name: String,
}

/// Who makes the model `id` (`mistral/devstral`, `openrouter/qwen/coder`); `None` for a program's
/// own model.
pub fn maker(id: &str) -> Option<Maker> {
    let (by, _) = id.rsplit_once('/')?;
    let by: Vec<(&str, &str)> = by.rsplit('/').map(known).collect();
    let names: Vec<&str> = by.iter().map(|(_, name)| *name).collect();
    Some(Maker {
        key: by.first()?.0.to_owned(),
        name: names.join(", "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_says_who_makes_it_and_what_it_is_reached_through() {
        let said = |id: &str| maker(id).map(|maker| (maker.key, maker.name));
        let of = |key: &str, name: &str| Some((key.to_owned(), name.to_owned()));
        assert_eq!(said("mistral/devstral"), of("mistral", "Mistral"));
        assert_eq!(said("x-ai/grok"), of("xai", "xAI"));
        assert_eq!(said("somewhere/else"), of("somewhere", "somewhere"));
        assert_eq!(
            said("openrouter/qwen/coder"),
            of("qwen", "Qwen, OpenRouter")
        );
        assert_eq!(said("opus"), None);
    }
}
