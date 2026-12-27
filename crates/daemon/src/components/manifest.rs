//! What there is to install. Published by <https://github.com/Avocado-Desktop/components>.
use std::{collections::BTreeMap, env::consts};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub tools: Vec<Tool>,
    /// In the order to ask them.
    pub resolvers: Vec<Resolver>,
    /// Those that only helpers need. They are large, so they are installed when one of those is used first.
    #[serde(default)]
    pub optional_tools: Vec<Tool>,
    /// Programs with a window of their own, for what the listener has to do somewhere else.
    #[serde(default)]
    pub helpers: Vec<Helper>,
    /// A request that any resolver can answer, to try an update with.
    pub trial: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub version: String,
}

#[derive(Debug, Deserialize)]
pub struct Tool {
    #[serde(flatten)]
    pub about: About,
    /// By platform.
    downloads: BTreeMap<String, ToolDownload>,
}
#[derive(Debug, Deserialize)]
pub struct ToolDownload {
    #[serde(flatten)]
    pub archive: Archive,
    /// Where it is in the archive.
    pub program: String,
}
impl Tool {
    /// None if it doesn't exist for this platform.
    pub fn download(&self) -> Option<&ToolDownload> {
        self.downloads.get(&format!("{}-{}", consts::ARCH, consts::OS))
    }
}

#[derive(Debug, Deserialize)]
pub struct Resolver {
    #[serde(flatten)]
    pub about: About,
    pub archive: Archive,
    pub prepare: Vec<String>,
    #[serde(flatten)]
    pub usage: Usage,
}
#[derive(Debug, Deserialize)]
pub struct Helper {
    #[serde(flatten)]
    pub about: About,
    pub archive: Archive,
    #[serde(flatten)]
    pub start: Start,
}
/// How to run a helper. `{temporary}` stands for a folder that is gone afterwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Start {
    /// The id of the optional tool that runs it.
    pub tool: String,
    pub run: Vec<String>,
}
/// How to run a resolver. `{data}` and `{shared}` stand for folders: one of this version, and one of all versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// The id of what runs it.
    pub tool: String,
    /// Parts of a request that it may see, beyond which song it is about.
    #[serde(default)]
    pub accepts: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub run: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Archive {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Manifest {
    /// Ids and versions become names of folders, so they can't be just anything.
    pub fn is_sound(&self) -> bool {
        let safe = |name: &str| {
            let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+');
            !name.is_empty() && name.len() <= 64 && !name.starts_with('.') && name.chars().all(allowed)
        };
        let abouts: Vec<_> = self.abouts().chain(self.optional()).collect();
        let unique = |about: &About| abouts.iter().filter(|other| other.id == about.id).count() == 1;
        let runs = |resolver: &Resolver| self.tools.iter().any(|tool| tool.about.id == resolver.usage.tool);
        abouts.iter().all(|about| safe(&about.id) && safe(&about.version) && unique(about)) && self.resolvers.iter().all(runs) && {
            let starts = |helper: &Helper| self.optional_tools.iter().any(|tool| tool.about.id == helper.start.tool);
            self.helpers.iter().all(starts)
        }
    }
    pub fn optional(&self) -> impl Iterator<Item = &About> {
        self.helpers.iter().map(|it| &it.about).chain(self.optional_tools.iter().map(|it| &it.about))
    }
    pub fn dependencies(&self) -> impl Iterator<Item = &About> {
        self.tools.iter().chain(&self.optional_tools).map(|it| &it.about)
    }
    /// As they are listed: what the listener cares about comes first.
    pub fn abouts(&self) -> impl Iterator<Item = &About> {
        self.resolvers.iter().map(|it| &it.about).chain(self.tools.iter().map(|it| &it.about))
    }
}
