use std::collections::HashSet;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::models::{CatalogEntry, CatalogSourceKind};

pub struct CatalogGroup {
    pub name: &'static str,
    pub categories: &'static [&'static str],
}

#[derive(Debug, Clone)]
pub struct StarterPack {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub badge: &'static str,
    pub feed_urls: &'static [&'static str],
}

pub const CATALOG_GROUPS: &[CatalogGroup] = &[
    CatalogGroup {
        name: "Tech, AI & Code",
        categories: &[
            "Tech & Gadgets",
            "AI & Machine Learning",
            "Programming & Software",
            "Linux & Open Source",
            "Cybersecurity & Privacy",
            "Web & Frontend",
            "Hardware & Makers",
        ],
    },
    CatalogGroup {
        name: "Culture, Gaming & Music",
        categories: &[
            "Gaming & Interactive",
            "Music & Audio",
            "Film, TV & Streaming",
            "Books, Essays & Ideas",
        ],
    },
    CatalogGroup {
        name: "3D, VFX & Creative",
        categories: &[
            "3D, Blender & Animation",
            "VFX & Motion Graphics",
            "Design & Typography",
            "Photography & Visual Arts",
            "Architecture & Interiors",
        ],
    },
    CatalogGroup {
        name: "Science & Space",
        categories: &[
            "Science & Research",
            "Space & Astronomy",
            "Climate & Energy",
            "Health & Medicine",
        ],
    },
    CatalogGroup {
        name: "News & Society",
        categories: &[
            "World & Breaking News",
            "Politics & Policy",
            "Economics & Markets",
        ],
    },
    CatalogGroup {
        name: "Business & Lifestyle",
        categories: &[
            "Business & Leadership",
            "Startups & Venture",
            "Finance & Investing",
            "Marketing & Growth",
            "Product & Productivity",
            "Sports",
            "Food & Cooking",
            "Travel & Outdoors",
        ],
    },
];

pub fn all_catalog_categories() -> Vec<&'static str> {
    CATALOG_GROUPS
        .iter()
        .flat_map(|g| g.categories.iter().copied())
        .collect()
}

/// Convert a YouTube channel RSS URL (`channel_id=UC...`) into the official Shorts-free
/// uploads playlist RSS URL (`playlist_id=UULF...`).
pub fn youtube_shorts_free_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("channel_id=")?;
    let channel_id = rest.split('&').next()?.trim();
    if let Some(suffix) = channel_id.strip_prefix("UC")
        && suffix.len() >= 10
    {
        return Some(format!(
            "https://www.youtube.com/feeds/videos.xml?playlist_id=UULF{suffix}"
        ));
    }
    None
}

/// Map legacy or custom subscription folder names to canonical Newsstand categories.
pub fn normalize_subscription_category(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "art and animation" | "blender" | "technical art & animation" | "3d & animation" => {
            "3D, Blender & Animation".into()
        }
        "vfx & motion graphics" | "vfx" => "VFX & Motion Graphics".into(),
        "development and coding" | "coding" | "programming" => "Programming & Software".into(),
        "gaming" | "games" => "Gaming & Interactive".into(),
        "music" | "synths" | "audio" => "Music & Audio".into(),
        "film, tv & music" | "movies" | "streaming" => "Film, TV & Streaming".into(),
        "technology and science" | "tech & engineering" | "tech" => "Tech & Gadgets".into(),
        "" => "General".into(),
        _ => trimmed.to_string(),
    }
}

/// Theme hue for a category mark. The UI maps these onto the live Omarchy palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CategoryHue {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Magenta,
    Neutral,
}

/// A stable icon and color for one topic. Aliases such as "Music" and "Music & Audio" share a brand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryBrand {
    pub icon: &'static str,
    pub hue: CategoryHue,
}

const CUSTOM_ICONS: [&str; 8] = ["●", "▲", "■", "♪", "♠", "♥", "♦", "☼"];
const CUSTOM_HUES: [CategoryHue; 7] = [
    CategoryHue::Red,
    CategoryHue::Orange,
    CategoryHue::Yellow,
    CategoryHue::Green,
    CategoryHue::Cyan,
    CategoryHue::Blue,
    CategoryHue::Magenta,
];

pub fn category_brand(name: &str) -> CategoryBrand {
    use CategoryHue::*;
    let canonical = normalize_subscription_category(name);
    let known = match canonical.as_str() {
        "Tech & Gadgets" => Some(CategoryBrand { icon: "*", hue: Cyan }),
        "AI & Machine Learning" => Some(CategoryBrand { icon: "λ", hue: Magenta }),
        "Programming & Software" => Some(CategoryBrand { icon: ">", hue: Green }),
        "Linux & Open Source" => Some(CategoryBrand { icon: "π", hue: Orange }),
        "Cybersecurity & Privacy" => Some(CategoryBrand { icon: "!", hue: Red }),
        "Web & Frontend" => Some(CategoryBrand { icon: "#", hue: Blue }),
        "Hardware & Makers" => Some(CategoryBrand { icon: "+", hue: Yellow }),
        "Gaming & Interactive" => Some(CategoryBrand { icon: "♠", hue: Magenta }),
        "Music & Audio" => Some(CategoryBrand { icon: "♪", hue: Yellow }),
        "Film, TV & Streaming" => Some(CategoryBrand { icon: "▲", hue: Red }),
        "Books, Essays & Ideas" => Some(CategoryBrand { icon: "§", hue: Blue }),
        "3D, Blender & Animation" => Some(CategoryBrand { icon: "▲", hue: Cyan }),
        "VFX & Motion Graphics" => Some(CategoryBrand { icon: "☼", hue: Magenta }),
        "Design & Typography" => Some(CategoryBrand { icon: "♦", hue: Yellow }),
        "Photography & Visual Arts" => Some(CategoryBrand { icon: "●", hue: Orange }),
        "Architecture & Interiors" => Some(CategoryBrand { icon: "⌂", hue: Green }),
        "Science & Research" => Some(CategoryBrand { icon: "π", hue: Green }),
        "Space & Astronomy" => Some(CategoryBrand { icon: "☿", hue: Blue }),
        "Climate & Energy" => Some(CategoryBrand { icon: "☼", hue: Cyan }),
        "Health & Medicine" => Some(CategoryBrand { icon: "♥", hue: Red }),
        "World & Breaking News" => Some(CategoryBrand { icon: "●", hue: Red }),
        "Politics & Policy" => Some(CategoryBrand { icon: "‡", hue: Orange }),
        "Economics & Markets" => Some(CategoryBrand { icon: "$", hue: Yellow }),
        "Business & Leadership" => Some(CategoryBrand { icon: "♦", hue: Blue }),
        "Startups & Venture" => Some(CategoryBrand { icon: "▲", hue: Magenta }),
        "Finance & Investing" => Some(CategoryBrand { icon: "$", hue: Green }),
        "Marketing & Growth" => Some(CategoryBrand { icon: "&", hue: Orange }),
        "Product & Productivity" => Some(CategoryBrand { icon: "■", hue: Cyan }),
        "Sports" => Some(CategoryBrand { icon: "♠", hue: Yellow }),
        "Food & Cooking" => Some(CategoryBrand { icon: "☺", hue: Red }),
        "Travel & Outdoors" => Some(CategoryBrand { icon: "☼", hue: Blue }),
        "General" => Some(CategoryBrand { icon: "•", hue: Neutral }),
        _ => None,
    };
    if let Some(brand) = known {
        return brand;
    }
    let slot = brand_slot(&canonical);
    CategoryBrand {
        icon: CUSTOM_ICONS[slot % CUSTOM_ICONS.len()],
        hue: CUSTOM_HUES[slot % CUSTOM_HUES.len()],
    }
}

fn brand_slot(name: &str) -> usize {
    let mut hash: u32 = 2_166_136_261;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash as usize
}

/// Filter out known SEO content mills, dead legacy redirect hosts, and malformed feed URLs
/// during community OPML directory ingestion.
pub fn is_junk_feed_url(url: &str, title: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return true;
    }
    if lower.contains("localhost") || lower.contains("127.0.0.1") || lower.contains("example.com") {
        return true;
    }
    const BLOCKED_DOMAINS: &[&str] = &[
        "techncruncher.blogspot.com",
        "feedproxy.google.com/r/",
        "buzzfeed.com/index.xml",
        "clickhole.com",
        "boredpanda.com",
        "upworthy.com",
        "ranker.com",
        "screenrant.com",
        "cbr.com",
        "gamerant.com",
        "collider.com",
        "thegamer.com",
        "makeuseof.com",
        "howtogeek.com/feed/deals",
        "lifehacker.com/rss/deals",
    ];
    if BLOCKED_DOMAINS.iter().any(|d| lower.contains(d)) {
        return true;
    }
    let title_lower = title.trim().to_ascii_lowercase();
    if title_lower.is_empty() || title_lower == "untitled" || title_lower == "rss feed" {
        return true;
    }
    false
}

/// Curated one-click Starter Packs for instant onboarding across major domains.
pub fn starter_packs() -> Vec<StarterPack> {
    vec![
        StarterPack {
            id: "morning-wire",
            title: "The Morning Wire",
            subtitle: "High-signal global journalism, public media, and deep reporting.",
            badge: "NEWS",
            feed_urls: &[
                "https://www.theguardian.com/world/rss",
                "https://feeds.bbci.co.uk/news/world/rss.xml",
                "https://feeds.npr.org/1001/rss.xml",
                "https://rss.dw.com/rdf/rss-en-world",
                "https://www.theatlantic.com/feed/all/",
                "https://www.newsnationnow.com/feed/",
            ],
        },
        StarterPack {
            id: "ai-systems-frontier",
            title: "AI & Systems Frontier",
            subtitle: "Primary AI labs, Rust/systems craft, and top dev creators.",
            badge: "AI & CODE",
            feed_urls: &[
                "https://simonwillison.net/atom/everything/",
                "https://openai.com/news/rss.xml",
                "https://deepmind.google/blog/rss.xml",
                "https://huggingface.co/blog/feed.xml",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCsBjURrPoezykLs9EqgamOA",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCbfYPyITQ-7l4upoX8nvctg",
                "https://feeds.arstechnica.com/arstechnica/index",
                "https://hnrss.org/frontpage",
            ],
        },
        StarterPack {
            id: "gaming-hardware-core",
            title: "Gaming & Hardware Core",
            subtitle: "Reviews, PC hardware benchmarks, and video deep dives.",
            badge: "GAMING",
            feed_urls: &[
                "https://www.youtube.com/feeds/videos.xml?channel_id=UC9PBzalIcEQCsiIkq36PyUA",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UChIs72whgZI9w6d6FhwGGHA",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCZ7AeeVbyslLM_8-nVy2B8Q",
                "https://www.eurogamer.net/feed",
                "https://www.rockpapershotgun.com/feed",
                "https://www.pcgamer.com/rss/",
                "https://www.polygon.com/rss/index.xml",
                "https://feeds.ign.com/ign/all",
            ],
        },
        StarterPack {
            id: "3d-vfx-studio",
            title: "3D, VFX & Blender Studio",
            subtitle: "CG art, Blender dev, Houdini, technical art, and VFX breakdowns.",
            badge: "3D & VFX",
            feed_urls: &[
                "https://80.lv/feed/",
                "https://www.blendernation.com/feed/",
                "https://code.blender.org/index.php/feed/",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCegWLyW4CYzph4dYW-gYy0g",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCOKHwx1VCdgnxwbjyb9Iu1g",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCsn6cjffsvyOZCZxvGoJxGg",
                "https://entagma.com/feed/",
                "https://www.fxguide.com/feed/",
            ],
        },
        StarterPack {
            id: "music-synths-culture",
            title: "Music, Synths & Pop Culture",
            subtitle: "Album reviews, modular gear, music theory, and creator breakdowns.",
            badge: "MUSIC",
            feed_urls: &[
                "https://pitchfork.com/feed/feed-news/rss",
                "https://www.stereogum.com/feed/",
                "https://www.rollingstone.com/feed/",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCJquYOG5EL82sKTfH9aMA9Q",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCdcemy56JtVTrsFIOoqvV8g",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCt7fwAhXDy3oNFTAzF2o8Pw",
                "https://www.synthtopia.com/feed/",
                "https://loopopmusic.com/feed",
            ],
        },
        StarterPack {
            id: "space-science-curiosity",
            title: "Space & Deep Science",
            subtitle: "Orbital launches, physics explainers, and peer-reviewed discoveries.",
            badge: "SCIENCE",
            feed_urls: &[
                "https://www.nasa.gov/rss/dyn/breaking_news.rss",
                "https://www.newscientist.com/subject/space/feed/",
                "https://www.sciencedaily.com/rss/top/science.xml",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCHnyfMqiRRG1u-2MsSQLbXA",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCsXVk37bltHxD1rDPwtNM8Q",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UC6uKrU_WqJ1R2HMTY3LIx5Q",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCxzC4EngIsMrPmbm6Nxvb-A",
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCYO_jab_esuFRV4b17AJtAw",
            ],
        },
        StarterPack {
            id: "streaming-film-tv",
            title: "Streaming, Film & TV Desk",
            subtitle: "Hollywood trades, prestige TV, indie cinema, and pop culture.",
            badge: "STREAMING",
            feed_urls: &[
                "https://variety.com/feed/",
                "https://www.hollywoodreporter.com/feed/",
                "https://www.indiewire.com/feed/",
                "https://deadline.com/feed/",
                "https://www.slashfilm.com/feed/",
                "https://www.avclub.com/rss",
                "https://www.npr.org/rss/rss.php?id=1008",
            ],
        },
    ]
}

type FeedRow = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static [&'static str]);

/// Rich curated feed directory inspired by Feedly's Discover bundles and awesome-rss-feeds.
pub fn curated_catalog() -> Vec<CatalogEntry> {
    let rows: &[FeedRow] = &[
        // --- Tech & Gadgets ---
        ("Ars Technica", "https://feeds.arstechnica.com/arstechnica/index", "https://arstechnica.com", "Tech & Gadgets", "In-depth journalism on technology, science, hardware, and policy.", &["tech", "hardware", "science"]),
        ("The Verge", "https://www.theverge.com/rss/index.xml", "https://www.theverge.com", "Tech & Gadgets", "Consumer technology, gadgets, reviews, and platform news.", &["gadgets", "reviews", "tech"]),
        ("Wired", "https://www.wired.com/feed/rss", "https://www.wired.com", "Tech & Gadgets", "How emerging technology reshapes culture, business, and society.", &["culture", "tech", "future"]),
        ("Hacker News Frontpage", "https://hnrss.org/frontpage", "https://news.ycombinator.com", "Tech & Gadgets", "Community-voted engineering, startup, and computing stories.", &["hn", "engineering", "startups"]),
        ("TechCrunch", "https://techcrunch.com/feed/", "https://techcrunch.com", "Tech & Gadgets", "Breaking technology news, startups, and product launches.", &["tech", "startups", "launches"]),
        ("MIT Technology Review", "https://www.technologyreview.com/feed/", "https://www.technologyreview.com", "Tech & Gadgets", "Independent reporting on emerging technologies from MIT.", &["research", "future", "ai"]),
        ("Daring Fireball", "https://daringfireball.net/feeds/main", "https://daringfireball.net", "Tech & Gadgets", "John Gruber on Apple, software craft, and consumer tech.", &["apple", "opinion", "craft"]),
        ("Engadget", "https://www.engadget.com/rss.xml", "https://www.engadget.com", "Tech & Gadgets", "Consumer electronics news, hands-on reviews, and buyer guides.", &["gadgets", "reviews", "electronics"]),
        ("404 Media", "https://www.404media.co/rss/", "https://www.404media.co", "Tech & Gadgets", "Independent investigative reporting on tech, AI, and internet culture.", &["investigative", "tech", "culture"]),

        // --- AI & Machine Learning ---
        ("Simon Willison's Weblog", "https://simonwillison.net/atom/everything/", "https://simonwillison.net", "AI & Machine Learning", "Practical LLM engineering, Datasette, agents, and Python notes.", &["llm", "agents", "python"]),
        ("Hugging Face Blog", "https://huggingface.co/blog/feed.xml", "https://huggingface.co/blog", "AI & Machine Learning", "Open-source ML models, datasets, transformers, and research.", &["ml", "open-source", "models"]),
        ("Lil'Log", "https://lilianweng.github.io/index.xml", "https://lilianweng.github.io", "AI & Machine Learning", "Deep technical essays on LLMs, RL, agents, and diffusion models.", &["research", "agents", "deep-learning"]),
        ("Import AI", "https://importai.substack.com/feed", "https://importai.substack.com", "AI & Machine Learning", "Jack Clark's weekly newsletter on AI research and policy.", &["newsletter", "policy", "research"]),
        ("OpenAI News", "https://openai.com/news/rss.xml", "https://openai.com/news", "AI & Machine Learning", "Official product releases and research updates from OpenAI.", &["openai", "research", "models"]),
        ("Google DeepMind Blog", "https://deepmind.google/blog/rss.xml", "https://deepmind.google/blog", "AI & Machine Learning", "AI research breakthroughs from Google DeepMind.", &["deepmind", "research", "science"]),
        ("The Batch (DeepLearning.AI)", "https://www.deeplearning.ai/the-batch/feed/", "https://www.deeplearning.ai/the-batch/", "AI & Machine Learning", "Andrew Ng's weekly roundup of AI engineering and industry news.", &["weekly", "ml", "industry"]),
        ("Ahead of AI", "https://magazine.sebastianraschka.com/feed", "https://magazine.sebastianraschka.com", "AI & Machine Learning", "Sebastian Raschka's deep dives into LLM architecture and training.", &["llm", "architecture", "papers"]),

        // --- Programming & Software ---
        ("Lobsters", "https://lobste.rs/rss", "https://lobste.rs", "Programming & Software", "Computing-focused community for systems, languages, and craft.", &["programming", "systems", "pl"]),
        ("This Week in Rust", "https://this-week-in-rust.org/rss.xml", "https://this-week-in-rust.org", "Programming & Software", "Weekly digest of Rust news, RFCs, crates, and walkthroughs.", &["rust", "weekly", "systems"]),
        ("Zed Blog", "https://zed.dev/blog.rss", "https://zed.dev/blog", "Programming & Software", "High-performance editor architecture, GPUI, and Rust engineering.", &["zed", "gpui", "rust"]),
        ("Julia Evans", "https://jvns.ca/atom.xml", "https://jvns.ca", "Programming & Software", "Accessible deep dives into Linux, networking, git, and debugging.", &["debugging", "networking", "learning"]),
        ("Martin Fowler", "https://martinfowler.com/feed.atom", "https://martinfowler.com", "Programming & Software", "Software architecture, refactoring, and engineering practices.", &["architecture", "design", "craft"]),
        ("Pragmatic Engineer", "https://newsletter.pragmaticengineer.com/feed", "https://newsletter.pragmaticengineer.com", "Programming & Software", "Big tech engineering culture, systems, and industry analysis.", &["engineering", "career", "systems"]),
        ("Cloudflare Blog", "https://blog.cloudflare.com/rss/", "https://blog.cloudflare.com", "Programming & Software", "Internet infrastructure, networking, Rust, and distributed systems.", &["networking", "distributed", "rust"]),
        ("Overreacted", "https://overreacted.io/rss.xml", "https://overreacted.io", "Programming & Software", "Dan Abramov's essays on software mental models and UI.", &["react", "javascript", "essays"]),
        ("Go Blog", "https://go.dev/blog/feed.atom", "https://go.dev/blog", "Programming & Software", "Official engineering posts and releases from the Go team.", &["golang", "systems", "backend"]),

        // --- Linux & Open Source ---
        ("LWN.net", "https://lwn.net/headlines/rss", "https://lwn.net", "Linux & Open Source", "Authoritative Linux kernel and free-software journalism.", &["linux", "kernel", "foss"]),
        ("Phoronix", "https://www.phoronix.com/rss.php", "https://www.phoronix.com", "Linux & Open Source", "Linux hardware benchmarks, Mesa, Wayland, and kernel tracking.", &["linux", "benchmarks", "wayland"]),
        ("Arch Linux News", "https://archlinux.org/feeds/news/", "https://archlinux.org", "Linux & Open Source", "Official Arch Linux announcements and upgrade advisories.", &["arch", "omarchy", "distro"]),
        ("OMG! Linux", "https://www.omglinux.com/feed/", "https://www.omglinux.com", "Linux & Open Source", "Desktop Linux apps, releases, and open-source ecosystem news.", &["desktop", "apps", "linux"]),
        ("GamingOnLinux", "https://www.gamingonlinux.com/article_rss.php", "https://www.gamingonlinux.com", "Linux & Open Source", "Linux gaming, Proton, SteamOS, and Mesa news.", &["linux", "gaming", "proton"]),
        ("9to5Linux", "https://9to5linux.com/feed", "https://9to5linux.com", "Linux & Open Source", "Daily coverage of Linux releases, kernels, and open-source tools.", &["linux", "releases", "foss"]),
        ("Linuxiac", "https://linuxiac.com/feed/", "https://linuxiac.com", "Linux & Open Source", "Linux news, distro reviews, and sysadmin tutorials.", &["linux", "tutorials", "distro"]),

        // --- Cybersecurity & Privacy ---
        ("Krebs on Security", "https://krebsonsecurity.com/feed/", "https://krebsonsecurity.com", "Cybersecurity & Privacy", "Investigative reporting on cybercrime and data breaches.", &["infosec", "breaches", "investigative"]),
        ("Schneier on Security", "https://www.schneier.com/feed/atom/", "https://www.schneier.com", "Cybersecurity & Privacy", "Bruce Schneier on cryptography, security, and tech policy.", &["crypto", "security", "policy"]),
        ("BleepingComputer", "https://www.bleepingcomputer.com/feed/", "https://www.bleepingcomputer.com", "Cybersecurity & Privacy", "Breaking cybersecurity vulnerabilities, ransomware, and fixes.", &["vulnerabilities", "news", "infosec"]),
        ("The Hacker News", "https://feeds.feedburner.com/TheHackersNews", "https://thehackernews.com", "Cybersecurity & Privacy", "Global cybersecurity news, CVEs, and threat intelligence.", &["cve", "threats", "infosec"]),
        ("Dark Reading", "https://www.darkreading.com/rss.xml", "https://www.darkreading.com", "Cybersecurity & Privacy", "Enterprise security analysis, threat research, and defense.", &["enterprise", "defense", "infosec"]),
        ("EFF Deeplinks", "https://www.eff.org/rss/updates.xml", "https://www.eff.org/deeplinks", "Cybersecurity & Privacy", "Digital privacy, free expression, and civil liberties updates.", &["privacy", "rights", "policy"]),
        ("Troy Hunt", "https://www.troyhunt.com/rss/", "https://www.troyhunt.com", "Cybersecurity & Privacy", "Web security, data breaches, and Have I Been Pwned insights.", &["websec", "breaches", "privacy"]),

        // --- Web & Frontend ---
        ("CSS-Tricks", "https://css-tricks.com/feed/", "https://css-tricks.com", "Web & Frontend", "Modern CSS layout techniques, frontend craft, and guides.", &["css", "frontend", "web"]),
        ("web.dev", "https://web.dev/static/blog/feed.xml", "https://web.dev/blog", "Web & Frontend", "Modern web platform capabilities, Core Web Vitals, and Chrome.", &["web", "performance", "standards"]),
        ("Josh W. Comeau", "https://www.joshwcomeau.com/rss.xml", "https://www.joshwcomeau.com", "Web & Frontend", "Interactive tutorials on CSS, React, animation, and UI craft.", &["css", "react", "interactive"]),
        ("Ahmad Shadeed", "https://ishadeed.com/feed.xml", "https://ishadeed.com", "Web & Frontend", "Visual deep dives into CSS layout, RTL, and responsive design.", &["css", "layout", "visual"]),
        ("A List Apart", "https://alistapart.com/main/feed/", "https://alistapart.com", "Web & Frontend", "Web standards, accessibility, content strategy, and code.", &["standards", "accessibility", "web"]),
        ("MDN Blog", "https://developer.mozilla.org/en-US/blog/rss.xml", "https://developer.mozilla.org/en-US/blog/", "Web & Frontend", "Open web platform guides, browser APIs, and MDN updates.", &["mdn", "web", "apis"]),

        // --- Hardware & Makers ---
        ("Hackaday", "https://hackaday.com/blog/feed/", "https://hackaday.com", "Hardware & Makers", "Fresh hardware hacks, embedded electronics, and maker builds.", &["diy", "electronics", "embedded"]),
        ("Adafruit Blog", "https://blog.adafruit.com/feed/", "https://blog.adafruit.com", "Hardware & Makers", "Open-source hardware, microcontrollers, 3D printing, and CircuitPython.", &["makers", "microcontrollers", "3d-printing"]),
        ("Raspberry Pi News", "https://www.raspberrypi.com/news/feed/", "https://www.raspberrypi.com/news/", "Hardware & Makers", "Official Raspberry Pi projects, boards, and community spotlights.", &["raspberry-pi", "sbc", "diy"]),
        ("Tom's Hardware", "https://www.tomshardware.com/feeds/all", "https://www.tomshardware.com", "Hardware & Makers", "CPU, GPU, storage benchmarks, and PC hardware news.", &["pc", "gpu", "benchmarks"]),
        ("CNX Software", "https://www.cnx-software.com/feed/", "https://www.cnx-software.com", "Hardware & Makers", "Embedded Linux boards, RISC-V, ESP32, and mini-PC reviews.", &["embedded", "riscv", "sbc"]),
        ("ServeTheHome", "https://www.servethehome.com/feed/", "https://www.servethehome.com", "Hardware & Makers", "Homelab servers, networking switches, workstations, and mini PCs.", &["homelab", "servers", "networking"]),

        // --- Business & Leadership ---
        ("Harvard Business Review", "https://feeds.hbr.org/harvardbusiness", "https://hbr.org", "Business & Leadership", "Management research, strategy, and leadership essays.", &["leadership", "strategy", "management"]),
        ("Stratechery", "https://stratechery.com/feed/", "https://stratechery.com", "Business & Leadership", "Ben Thompson's analysis of tech business models and strategy.", &["strategy", "tech", "analysis"]),
        ("Fast Company", "https://www.fastcompany.com/latest/rss", "https://www.fastcompany.com", "Business & Leadership", "Innovation in business, workplace culture, and design.", &["innovation", "business", "culture"]),
        ("Farnam Street", "https://fs.blog/feed/", "https://fs.blog", "Business & Leadership", "Mental models, decision making, and timeless wisdom.", &["mental-models", "decisions", "thinking"]),
        ("MIT Sloan Management Review", "https://sloanreview.mit.edu/feed/", "https://sloanreview.mit.edu", "Business & Leadership", "Research-backed insights on digital transformation and leadership.", &["management", "research", "strategy"]),
        ("Seth's Blog", "https://seths.blog/feed/", "https://seths.blog", "Business & Leadership", "Seth Godin's daily reflections on leadership, work, and ideas.", &["daily", "ideas", "leadership"]),

        // --- Startups & Venture ---
        ("Paul Graham Essays", "http://www.aaronsw.com/2002/feeds/pgessays.rss", "https://paulgraham.com", "Startups & Venture", "Foundational essays on startups, founders, and independent thinking.", &["startups", "essays", "yc"]),
        ("a16z", "https://a16z.com/feed/", "https://a16z.com", "Startups & Venture", "Andreessen Horowitz essays on AI, software, and venture.", &["vc", "software", "startups"]),
        ("Benedict Evans", "https://www.ben-evans.com/benedictevans?format=rss", "https://www.ben-evans.com", "Startups & Venture", "Macro trends in technology, mobile, AI, and media.", &["analysis", "macro", "tech"]),
        ("First Round Review", "https://review.firstround.com/feed.xml", "https://review.firstround.com", "Startups & Venture", "Tactical startup playbooks from operators and founders.", &["founders", "playbooks", "hiring"]),
        ("Indie Hackers", "https://www.indiehackers.com/feed.xml", "https://www.indiehackers.com", "Startups & Venture", "Bootstrapped founders building profitable independent products.", &["bootstrapping", "indie", "saas"]),
        ("Y Combinator Blog", "https://www.ycombinator.com/blog/rss/", "https://www.ycombinator.com/blog", "Startups & Venture", "Startup advice, founder stories, and YC announcements.", &["yc", "founders", "startups"]),

        // --- Finance & Investing ---
        ("Collaborative Fund", "https://collabfund.com/blog/feed/", "https://collabfund.com/blog/", "Finance & Investing", "Morgan Housel and team on psychology of money and investing.", &["investing", "psychology", "money"]),
        ("A Wealth of Common Sense", "https://awealthofcommonsense.com/feed/", "https://awealthofcommonsense.com", "Finance & Investing", "Ben Carlson on markets, personal finance, and long-term investing.", &["markets", "personal-finance", "investing"]),
        ("WSJ Markets", "https://feeds.a.dj.com/rss/RSSMarketsMain.xml", "https://www.wsj.com/finance", "Finance & Investing", "Wall Street Journal coverage of global markets and finance.", &["markets", "stocks", "wsj"]),
        ("Calculated Risk", "https://www.calculatedriskblog.com/feeds/posts/default", "https://www.calculatedriskblog.com", "Finance & Investing", "Data-driven analysis of housing, macroeconomics, and credit.", &["housing", "macro", "data"]),
        ("Of Dollars And Data", "https://ofdollarsanddata.com/feed/", "https://ofdollarsanddata.com", "Finance & Investing", "Nick Maggiulli's data-driven personal finance and investing essays.", &["data", "personal-finance", "wealth"]),
        ("Mr. Money Mustache", "https://www.mrmoneymustache.com/feed/", "https://www.mrmoneymustache.com", "Finance & Investing", "Financial independence, frugality, and intentional living.", &["fire", "frugality", "lifestyle"]),

        // --- Marketing & Growth ---
        ("Moz Blog", "https://moz.com/feeds/blog.rss", "https://moz.com/blog", "Marketing & Growth", "SEO research, search marketing, and content strategy.", &["seo", "search", "marketing"]),
        ("Ahrefs Blog", "https://ahrefs.com/blog/feed/", "https://ahrefs.com/blog", "Marketing & Growth", "Data-backed SEO, content marketing, and organic growth studies.", &["seo", "growth", "content"]),
        ("HubSpot Marketing", "https://blog.hubspot.com/marketing/rss.xml", "https://blog.hubspot.com/marketing", "Marketing & Growth", "Inbound marketing, campaigns, social strategy, and analytics.", &["inbound", "marketing", "analytics"]),
        ("Copyblogger", "https://copyblogger.com/feed/", "https://copyblogger.com", "Marketing & Growth", "Persuasive copywriting and content marketing craft.", &["copywriting", "writing", "content"]),
        ("GrowthHackers", "https://community.growthhackers.com/feed", "https://growthhackers.com", "Marketing & Growth", "Growth experiments, acquisition loops, and retention tactics.", &["growth", "experiments", "product"]),
        ("Search Engine Land", "https://searchengineland.com/feed", "https://searchengineland.com", "Marketing & Growth", "Daily search industry updates, SEO, and paid media news.", &["search", "seo", "news"]),

        // --- Product & Productivity ---
        ("Lenny's Newsletter", "https://www.lennysnewsletter.com/feed", "https://www.lennysnewsletter.com", "Product & Productivity", "Product management, growth, and career advice from top operators.", &["product", "pm", "growth"]),
        ("SVPG (Marty Cagan)", "https://www.svpg.com/feed/", "https://www.svpg.com/articles/", "Product & Productivity", "Silicon Valley Product Group on empowered product teams.", &["product", "teams", "strategy"]),
        ("Cal Newport", "https://calnewport.com/blog/feed/", "https://calnewport.com", "Product & Productivity", "Deep work, digital minimalism, and focused knowledge work.", &["deep-work", "focus", "productivity"]),
        ("Ness Labs", "https://nesslabs.com/feed", "https://nesslabs.com", "Product & Productivity", "Neuroscience-backed essays on mindful productivity and learning.", &["learning", "mindful", "thinking"]),
        ("Mind the Product", "https://www.mindtheproduct.com/feed/", "https://www.mindtheproduct.com", "Product & Productivity", "Product craft, discovery, roadmaps, and UX alignment.", &["product", "discovery", "ux"]),
        ("Zen Habits", "https://zenhabits.net/feed/", "https://zenhabits.net", "Product & Productivity", "Simplicity, mindful habits, and calm daily routines.", &["habits", "minimalism", "calm"]),

        // --- World & Breaking News ---
        ("BBC World News", "https://feeds.bbci.co.uk/news/world/rss.xml", "https://www.bbc.com/news/world", "World & Breaking News", "Global headlines and international reporting from BBC News.", &["world", "breaking", "news"]),
        ("NPR News", "https://feeds.npr.org/1001/rss.xml", "https://www.npr.org", "World & Breaking News", "National and global journalism from National Public Radio.", &["news", "world", "us"]),
        ("The Guardian World", "https://www.theguardian.com/world/rss", "https://www.theguardian.com/world", "World & Breaking News", "International news, analysis, and features from The Guardian.", &["world", "reporting", "uk"]),
        ("Al Jazeera", "https://www.aljazeera.com/xml/rss/all.xml", "https://www.aljazeera.com", "World & Breaking News", "Global breaking news and international affairs coverage.", &["international", "news", "world"]),
        ("NYT World", "https://rss.nytimes.com/services/xml/rss/nyt/World.xml", "https://www.nytimes.com/section/world", "World & Breaking News", "International reporting from The New York Times.", &["world", "nyt", "journalism"]),
        ("DW World News", "https://rss.dw.com/rdf/rss-en-world", "https://www.dw.com", "World & Breaking News", "European and global news from Deutsche Welle.", &["europe", "world", "news"]),
        ("CBC World", "https://www.cbc.ca/webfeed/rss/rss-world", "https://www.cbc.ca/news/world", "World & Breaking News", "Global news dispatches from CBC News.", &["world", "canada", "news"]),

        // --- Politics & Policy ---
        ("Politico Playbook", "https://rss.politico.com/playbook.xml", "https://www.politico.com/playbook", "Politics & Policy", "Daily political briefing covering Washington and policy.", &["politics", "briefing", "policy"]),
        ("The Atlantic", "https://www.theatlantic.com/feed/all/", "https://www.theatlantic.com", "Politics & Policy", "Long-form journalism on politics, culture, and ideas.", &["longform", "politics", "culture"]),
        ("Lawfare", "https://www.lawfaremedia.org/feed", "https://www.lawfaremedia.org", "Politics & Policy", "National security law, tech regulation, and constitutional policy.", &["law", "security", "policy"]),
        ("Brookings Institution", "https://www.brookings.edu/feed/", "https://www.brookings.edu", "Politics & Policy", "Public policy research across governance, global affairs, and economy.", &["research", "policy", "think-tank"]),
        ("Foreign Policy", "https://foreignpolicy.com/feed/", "https://foreignpolicy.com", "Politics & Policy", "Geopolitics, diplomacy, and international security analysis.", &["geopolitics", "diplomacy", "world"]),

        // --- Economics & Markets ---
        ("The Economist", "https://www.economist.com/finance-and-economics/rss.xml", "https://www.economist.com", "Economics & Markets", "Global economics, finance, and macroeconomic trends.", &["economics", "global", "finance"]),
        ("Marginal Revolution", "https://marginalrevolution.com/feed", "https://marginalrevolution.com", "Economics & Markets", "Tyler Cowen and Alex Tabarrok on economics, culture, and data.", &["economics", "links", "ideas"]),
        ("Financial Times", "https://www.ft.com/rss/home/international", "https://www.ft.com", "Economics & Markets", "Global business, markets, and economic reporting.", &["markets", "global", "ft"]),
        ("Noahpinion", "https://www.noahpinion.blog/feed", "https://www.noahpinion.blog", "Economics & Markets", "Noah Smith on industrial policy, macroeconomics, and tech.", &["macro", "policy", "economics"]),
        ("Federal Reserve News", "https://www.federalreserve.gov/feeds/press_all.xml", "https://www.federalreserve.gov", "Economics & Markets", "Official monetary policy announcements and economic releases.", &["central-bank", "rates", "macro"]),

        // --- Science & Research ---
        ("Quanta Magazine", "https://api.quantamagazine.org/feed/", "https://www.quantamagazine.org", "Science & Research", "Illuminating journalism on physics, math, biology, and CS.", &["physics", "math", "biology"]),
        ("ScienceDaily", "https://www.sciencedaily.com/rss/all.xml", "https://www.sciencedaily.com", "Science & Research", "Daily summaries of peer-reviewed research across all sciences.", &["research", "daily", "science"]),
        ("Phys.org", "https://phys.org/rss-feed/", "https://phys.org", "Science & Research", "Physics, earth science, tech, and chemistry research news.", &["physics", "science", "discoveries"]),
        ("Nature News", "https://www.nature.com/nature.rss", "https://www.nature.com", "Science & Research", "Latest research and science journalism from Nature.", &["journal", "research", "nature"]),
        ("New Scientist", "https://www.newscientist.com/feed/home/", "https://www.newscientist.com", "Science & Research", "Science and technology breakthroughs explained clearly.", &["science", "breakthroughs", "news"]),
        ("Live Science", "https://www.livescience.com/feeds/all", "https://www.livescience.com", "Science & Research", "Earth, archaeology, physics, health, and human discoveries.", &["science", "nature", "discoveries"]),
        ("Nautilus", "https://nautil.us/feed/", "https://nautil.us", "Science & Research", "Narrative essays connecting science, philosophy, and culture.", &["essays", "science", "culture"]),

        // --- Space & Astronomy ---
        ("NASA Breaking News", "https://www.nasa.gov/rss/dyn/breaking_news.rss", "https://www.nasa.gov", "Space & Astronomy", "Official mission dispatches and discoveries from NASA.", &["nasa", "missions", "space"]),
        ("Space.com", "https://www.space.com/feeds/all", "https://www.space.com", "Space & Astronomy", "Spaceflight launches, skywatching, and astronomy news.", &["spaceflight", "astronomy", "launches"]),
        ("Universe Today", "https://www.universetoday.com/feed/", "https://www.universetoday.com", "Space & Astronomy", "Independent astronomy and space exploration journalism.", &["astronomy", "cosmos", "space"]),
        ("SpaceNews", "https://spacenews.com/feed/", "https://spacenews.com", "Space & Astronomy", "Commercial spaceflight, satellites, and space policy.", &["spaceflight", "industry", "rockets"]),
        ("ESA Top News", "https://www.esa.int/rssfeed/TopNews", "https://www.esa.int", "Space & Astronomy", "European Space Agency launches, Earth observation, and missions.", &["esa", "missions", "europe"]),
        ("Astronomy Picture of the Day", "https://apod.nasa.gov/apod.rss", "https://apod.nasa.gov", "Space & Astronomy", "Daily cosmos photograph explained by professional astronomers.", &["daily", "photography", "astronomy"]),

        // --- Climate & Energy ---
        ("Carbon Brief", "https://www.carbonbrief.org/feed/", "https://www.carbonbrief.org", "Climate & Energy", "Data-driven journalism on climate science and energy policy.", &["climate", "data", "energy"]),
        ("Canary Media", "https://www.canarymedia.com/rss.rss", "https://www.canarymedia.com", "Climate & Energy", "Clean energy transition, grids, batteries, and electrification.", &["clean-energy", "grid", "batteries"]),
        ("Grist", "https://grist.org/feed/", "https://grist.org", "Climate & Energy", "Climate solutions, environmental justice, and sustainability.", &["climate", "solutions", "environment"]),
        ("CleanTechnica", "https://cleantechnica.com/feed/", "https://cleantechnica.com", "Climate & Energy", "Solar, EVs, storage, and renewable technology coverage.", &["ev", "solar", "renewables"]),
        ("Inside Climate News", "https://insideclimatenews.org/feed/", "https://insideclimatenews.org", "Climate & Energy", "Pulitzer-winning investigative environmental journalism.", &["investigative", "climate", "policy"]),
        ("Yale Environment 360", "https://e360.yale.edu/feed", "https://e360.yale.edu", "Climate & Energy", "Global environmental reporting and analysis from Yale.", &["ecology", "climate", "research"]),

        // --- Health & Medicine ---
        ("STAT News", "https://www.statnews.com/feed/", "https://www.statnews.com", "Health & Medicine", "Deep reporting on medicine, biotech, pharma, and public health.", &["biotech", "medicine", "health"]),
        ("Harvard Health Blog", "https://www.health.harvard.edu/blog/feed", "https://www.health.harvard.edu/blog", "Health & Medicine", "Evidence-based health guidance from Harvard Medical School.", &["wellness", "medicine", "evidence"]),
        ("KFF Health News", "https://kffhealthnews.org/feed/", "https://kffhealthnews.org", "Health & Medicine", "In-depth journalism on healthcare policy and medical systems.", &["healthcare", "policy", "public-health"]),
        ("Science-Based Medicine", "https://sciencebasedmedicine.org/feed/", "https://sciencebasedmedicine.org", "Health & Medicine", "Critical evaluation of medical claims and clinical evidence.", &["evidence", "science", "medicine"]),
        ("Medical News Today", "https://rss.medicalnewstoday.com/featurednews.xml", "https://www.medicalnewstoday.com", "Health & Medicine", "Accessible summaries of clinical studies and health news.", &["clinical", "health", "studies"]),
        ("Peter Attia", "https://peterattiamd.com/feed/", "https://peterattiamd.com", "Health & Medicine", "Longevity science, exercise physiology, and metabolic health.", &["longevity", "fitness", "nutrition"]),

        // --- Design & Typography ---
        ("Smashing Magazine", "https://www.smashingmagazine.com/feed/", "https://www.smashingmagazine.com", "Design & Typography", "UI/UX design, web accessibility, and frontend engineering.", &["ui", "ux", "web"]),
        ("It's Nice That", "https://www.itsnicethat.com/rss", "https://www.itsnicethat.com", "Design & Typography", "Graphic design, illustration, branding, and visual culture.", &["graphic-design", "illustration", "creative"]),
        ("Sidebar.io", "https://sidebar.io/feed.xml", "https://sidebar.io", "Design & Typography", "The five best curated design links every day.", &["curated", "daily", "design"]),
        ("Creative Boom", "https://www.creativeboom.com/feed/", "https://www.creativeboom.com", "Design & Typography", "Inspiration and interviews across art, graphic design, and type.", &["creative", "inspiration", "art"]),
        ("Fonts In Use", "https://fontsinuse.com/feed", "https://fontsinuse.com", "Design & Typography", "Real-world typography archive cataloging typefaces in context.", &["typography", "fonts", "archive"]),
        ("Nielsen Norman Group", "https://www.nngroup.com/feed/rss/", "https://www.nngroup.com", "Design & Typography", "Research-backed UX usability studies and interaction design.", &["ux", "research", "usability"]),
        ("Colossal", "https://www.thisiscolossal.com/feed/", "https://www.thisiscolossal.com", "Design & Typography", "Visual art, contemporary craft, sculpture, and design.", &["art", "craft", "visual"]),

        // --- Architecture & Interiors ---
        ("Dezeen", "https://www.dezeen.com/feed/", "https://www.dezeen.com", "Architecture & Interiors", "Global architecture, interior design, and industrial design news.", &["architecture", "interiors", "industrial"]),
        ("ArchDaily", "https://www.archdaily.com/rss", "https://www.archdaily.com", "Architecture & Interiors", "Architectural projects, drawings, and urban design worldwide.", &["architecture", "urbanism", "buildings"]),
        ("Design Milk", "https://design-milk.com/feed/", "https://design-milk.com", "Architecture & Interiors", "Modern architecture, minimalist interiors, and object design.", &["modern", "interiors", "objects"]),
        ("Architectural Digest", "https://www.architecturaldigest.com/feed/rss", "https://www.architecturaldigest.com", "Architecture & Interiors", "Notable homes, architecture, and interior design stories.", &["homes", "interiors", "architecture"]),
        ("Core77", "https://www.core77.com/rss/news.xml", "https://www.core77.com", "Architecture & Interiors", "Industrial design, product craft, and materials engineering.", &["industrial", "objects", "craft"]),

        // --- Photography & Visual Arts ---
        ("PetaPixel", "https://petapixel.com/feed/", "https://petapixel.com", "Photography & Visual Arts", "Camera gear reviews, photography news, and visual storytelling.", &["cameras", "photography", "gear"]),
        ("DPReview", "https://www.dpreview.com/feeds/news.xml", "https://www.dpreview.com", "Photography & Visual Arts", "Technical camera reviews, lenses, and imaging news.", &["cameras", "lenses", "reviews"]),
        ("Fstoppers", "https://fstoppers.com/rss.xml", "https://fstoppers.com", "Photography & Visual Arts", "Photography tutorials, lighting breakdowns, and industry critiques.", &["tutorials", "lighting", "photography"]),
        ("35mmc", "https://www.35mmc.com/feed/", "https://www.35mmc.com", "Photography & Visual Arts", "Film photography, compact cameras, and thoughtful photo essays.", &["film", "analog", "cameras"]),
        ("Hyperallergic", "https://hyperallergic.com/feed/", "https://hyperallergic.com", "Photography & Visual Arts", "Contemporary art criticism, museum exhibitions, and visual culture.", &["art", "criticism", "museums"]),

        // --- Books, Essays & Ideas ---
        ("Aeon", "https://aeon.co/feed.rss", "https://aeon.co", "Books, Essays & Ideas", "Deep essays on philosophy, science, psychology, and society.", &["philosophy", "essays", "ideas"]),
        ("Kottke.org", "https://feeds.kottke.org/main", "https://kottke.org", "Books, Essays & Ideas", "Jason Kottke's iconic blog of fine hypertext products since 1998.", &["culture", "links", "curated"]),
        ("The Marginalian", "https://www.themarginalian.org/feed/", "https://www.themarginalian.org", "Books, Essays & Ideas", "Maria Popova on literature, philosophy, art, and wonder.", &["books", "philosophy", "literature"]),
        ("Literary Hub", "https://lithub.com/feed/", "https://lithub.com", "Books, Essays & Ideas", "Daily literary essays, book excerpts, and publishing culture.", &["books", "reading", "literature"]),
        ("Longreads", "https://longreads.com/feed/", "https://longreads.com", "Books, Essays & Ideas", "Curated investigative and narrative long-form storytelling.", &["longform", "journalism", "reading"]),
        ("Astral Codex Ten", "https://www.astralcodexten.com/feed", "https://www.astralcodexten.com", "Books, Essays & Ideas", "Book reviews, rationality, science, and long-form analysis.", &["essays", "reviews", "analysis"]),

        // --- Film, TV & Streaming ---
        ("Variety", "https://variety.com/feed/", "https://variety.com", "Film, TV & Streaming", "Hollywood trades, streaming business, box office, and prestige TV.", &["streaming", "film", "hollywood"]),
        ("The Hollywood Reporter", "https://www.hollywoodreporter.com/feed/", "https://www.hollywoodreporter.com", "Film, TV & Streaming", "Entertainment industry scoops, awards season, and creator interviews.", &["hollywood", "tv", "streaming"]),
        ("IndieWire", "https://www.indiewire.com/feed/", "https://www.indiewire.com", "Film, TV & Streaming", "Independent cinema, festivals, filmmaking, and TV criticism.", &["film", "cinema", "tv"]),
        ("Deadline", "https://deadline.com/feed/", "https://deadline.com", "Film, TV & Streaming", "Breaking casting announcements, greenlights, and streaming deals.", &["streaming", "tv", "breaking"]),
        ("/Film", "https://www.slashfilm.com/feed/", "https://www.slashfilm.com", "Film, TV & Streaming", "Movie reviews, trailers, sci-fi & genre deep dives, and pop culture.", &["movies", "trailers", "pop-culture"]),
        ("RogerEbert.com", "https://www.rogerebert.com/feed", "https://www.rogerebert.com", "Film, TV & Streaming", "Film reviews, essays, and cinema criticism.", &["movies", "reviews", "criticism"]),
        ("The A.V. Club", "https://www.avclub.com/rss", "https://www.avclub.com", "Film, TV & Streaming", "Pop culture news, TV recaps, film, and comedy.", &["tv", "film", "pop-culture"]),
        ("NPR Arts & Culture", "https://www.npr.org/rss/rss.php?id=1008", "https://www.npr.org/sections/culture/", "Film, TV & Streaming", "Pop culture, music, books, television, and cultural commentary.", &["culture", "pop-culture", "npr"]),
        ("The Guardian Culture", "https://www.theguardian.com/culture/rss", "https://www.theguardian.com/culture", "Film, TV & Streaming", "Global arts, television, cinema, and cultural journalism.", &["culture", "film", "tv"]),

        // --- Music & Audio ---
        ("Pitchfork News", "https://pitchfork.com/feed/feed-news/rss", "https://pitchfork.com", "Music & Audio", "Independent music journalism, album reviews, and releases.", &["music", "indie", "reviews"]),
        ("Rolling Stone", "https://www.rollingstone.com/feed/", "https://www.rollingstone.com", "Music & Audio", "Music, pop culture, film, and long-form cultural reporting.", &["music", "pop-culture", "reviews"]),
        ("NME", "https://www.nme.com/feed", "https://www.nme.com", "Music & Audio", "Global music news, festivals, pop culture, and album reviews.", &["music", "festivals", "pop-culture"]),
        ("Stereogum", "https://www.stereogum.com/feed/", "https://www.stereogum.com", "Music & Audio", "New music premieres, indie rock, and music culture.", &["music", "albums", "culture"]),
        ("Bandcamp Daily", "https://daily.bandcamp.com/feed", "https://daily.bandcamp.com", "Music & Audio", "Deep dives into underground scenes and independent artists.", &["music", "underground", "indie"]),
        ("Synthtopia", "https://www.synthtopia.com/feed/", "https://www.synthtopia.com", "Music & Audio", "Synthesizers, modular gear, electronic music, and studio tools.", &["synths", "electronic", "gear"]),
        ("Ableton Blog", "https://www.ableton.com/en/blog/feeds/latest/", "https://www.ableton.com/en/blog/", "Music & Audio", "Music production techniques, artist workflows, and Ableton Live updates.", &["ableton", "production", "synths"]),
        ("Bedroom Producers Blog", "https://bedroomproducersblog.com/feed/", "https://bedroomproducersblog.com", "Music & Audio", "Free VST plugins, audio software deals, and studio gear reviews.", &["plugins", "production", "audio"]),
        ("Loopop Music", "https://loopopmusic.com/feed", "https://loopopmusic.com", "Music & Audio", "In-depth synthesizer tutorials, gear reviews, and electronic music tips.", &["synths", "tutorials", "gear"]),
        ("Elektronauts", "https://www.elektronauts.com/latest.rss", "https://www.elektronauts.com/latest", "Music & Audio", "Community discussions for Elektron hardware, synths, and grooveboxes.", &["community", "synths", "elektron"]),
        ("Rick Beato", "https://www.youtube.com/feeds/videos.xml?channel_id=UCJquYOG5EL82sKTfH9aMA9Q", "https://www.youtube.com/channel/UCJquYOG5EL82sKTfH9aMA9Q", "Music & Audio", "Music theory, classic song breakdowns, production, and artist interviews.", &["youtube", "music", "production"]),
        ("Andrew Huang", "https://www.youtube.com/feeds/videos.xml?channel_id=UCdcemy56JtVTrsFIOoqvV8g", "https://www.youtube.com/channel/UCdcemy56JtVTrsFIOoqvV8g", "Music & Audio", "Creative music production, modular synths, and sound design experiments.", &["youtube", "synths", "production"]),
        ("theneedledrop", "https://www.youtube.com/feeds/videos.xml?channel_id=UCt7fwAhXDy3oNFTAzF2o8Pw", "https://www.youtube.com/channel/UCt7fwAhXDy3oNFTAzF2o8Pw", "Music & Audio", "Anthony Fantano's album reviews, track roundups, and music commentary.", &["youtube", "reviews", "music"]),
        ("Arturia", "https://www.youtube.com/feeds/videos.xml?channel_id=UCkOvrKzWT6FW9DTSceCDoCA", "https://www.youtube.com/channel/UCkOvrKzWT6FW9DTSceCDoCA", "Music & Audio", "Official Arturia synth showcases, sound design, and software tutorials.", &["youtube", "synths", "arturia"]),
        ("Elektron", "https://www.youtube.com/feeds/videos.xml?channel_id=UCL0xWyrKvKkZkvXesqHLcow", "https://www.youtube.com/channel/UCL0xWyrKvKkZkvXesqHLcow", "Music & Audio", "Official Elektron hardware performances, firmware demos, and jams.", &["youtube", "synths", "elektron"]),
        ("sonicstate", "https://www.youtube.com/feeds/videos.xml?channel_id=UCW64y2tidRL5njv0JrQdvbA", "https://www.youtube.com/channel/UCW64y2tidRL5njv0JrQdvbA", "Music & Audio", "Synthesizer reviews, NAMM/Superbooth coverage, and Sonic TALK.", &["youtube", "synths", "reviews"]),

        // --- 3D, Blender & Animation ---
        ("80 Level", "https://80.lv/feed/", "https://80.lv", "3D, Blender & Animation", "Game art breakdowns, 3D pipelines, shaders, and real-time rendering.", &["3d", "gamedev", "art"]),
        ("BlenderNation", "https://www.blendernation.com/feed/", "https://www.blendernation.com", "3D, Blender & Animation", "Daily Blender news, community artwork, addons, and tutorials.", &["blender", "3d", "community"]),
        ("Blender Developers Blog", "https://code.blender.org/index.php/feed/", "https://code.blender.org", "3D, Blender & Animation", "Official Blender core engineering, Cycles, Eevee, and roadmap updates.", &["blender", "engineering", "3d"]),
        ("CG Channel", "https://www.cgchannel.com/feed/", "https://www.cgchannel.com", "3D, Blender & Animation", "News and tool releases for 3D artists, VFX, and animation studios.", &["cg", "3d", "tools"]),
        ("Lesterbanks", "https://feeds.feedburner.com/Lesterbanks", "https://lesterbanks.com", "3D, Blender & Animation", "Daily tutorials and workflow tips for Houdini, Maya, C4D, and Blender.", &["tutorials", "3d", "vfx"]),
        ("Aras' Website", "https://feeds.feedburner.com/LostInTheTriangles", "https://aras-p.info", "3D, Blender & Animation", "Graphics programming, rendering optimization, and Blender internals.", &["graphics", "rendering", "programming"]),
        ("Game Anim", "https://www.gameanim.com/feed/", "https://www.gameanim.com", "3D, Blender & Animation", "Game animation craft, reels, interviews, and technical breakdowns.", &["animation", "gamedev", "3d"]),
        ("Rigging Dojo", "https://www.riggingdojo.com/feed/", "https://www.riggingdojo.com", "3D, Blender & Animation", "Character rigging, technical art, and animation pipeline training.", &["rigging", "tech-art", "animation"]),
        ("GIMP News", "https://www.gimp.org/news.rdf", "https://www.gimp.org", "3D, Blender & Animation", "Official releases and development updates from the GIMP project.", &["gimp", "open-source", "art"]),
        ("BlenderDiplom", "https://www.blenderdiplom.com/index.php?format=feed&type=rss", "https://www.blenderdiplom.com/en/", "3D, Blender & Animation", "Blender tutorials, simulation guides, and artist interviews.", &["blender", "tutorials", "3d"]),
        ("Small Blender Things", "https://blenderthings.blogspot.com/feeds/posts/default", "https://blog.michelanders.nl", "3D, Blender & Animation", "Procedural nodes, Python scripting, and creative Blender experiments.", &["blender", "python", "procedural"]),
        ("Just to do Something Bad", "https://www.justtodosomethingbad.com/blog?format=RSS", "https://www.justtodosomethingbad.com", "3D, Blender & Animation", "Illustration, animation craft, and independent art essays.", &["art", "animation", "blog"]),
        ("Blender Guru", "https://www.youtube.com/feeds/videos.xml?channel_id=UCOKHwx1VCdgnxwbjyb9Iu1g", "https://www.youtube.com/channel/UCOKHwx1VCdgnxwbjyb9Iu1g", "3D, Blender & Animation", "Andrew Price's iconic Blender tutorials, lighting, and 3D industry talks.", &["youtube", "blender", "3d"]),
        ("Houdini (SideFX)", "https://www.youtube.com/feeds/videos.xml?channel_id=UCegWLyW4CYzph4dYW-gYy0g", "https://www.youtube.com/channel/UCegWLyW4CYzph4dYW-gYy0g", "3D, Blender & Animation", "Official SideFX Houdini procedural VFX talks, demos, and masterclasses.", &["youtube", "houdini", "procedural"]),
        ("CG Cookie – Learn Blender", "https://www.youtube.com/feeds/videos.xml?channel_id=UC9VayT7q3pQ7tdF-TG4Q0yQ", "https://www.youtube.com/channel/UC9VayT7q3pQ7tdF-TG4Q0yQ", "3D, Blender & Animation", "Structured Blender workflows, modeling, sculpting, and shading lessons.", &["youtube", "blender", "tutorials"]),
        ("Maya Learning Channel", "https://www.youtube.com/feeds/videos.xml?channel_id=UCHmAXsicpLK2EHMZo5_BtDA", "https://www.youtube.com/channel/UCHmAXsicpLK2EHMZo5_BtDA", "3D, Blender & Animation", "Official Autodesk Maya tutorials covering rigging, Bifrost, and animation.", &["youtube", "maya", "animation"]),

        // --- VFX & Motion Graphics ---
        ("fxguide", "https://www.fxguide.com/feed/", "https://www.fxguide.com", "VFX & Motion Graphics", "Authoritative visual effects breakdowns, virtual production, and film tech.", &["vfx", "film", "cg"]),
        ("Entagma", "https://entagma.com/feed/", "https://entagma.com", "VFX & Motion Graphics", "Advanced Houdini, procedural design, and mathematical motion graphics.", &["houdini", "procedural", "vfx"]),
        ("The Art of VFX", "https://www.artofvfx.com/?feed=rss2", "https://www.artofvfx.com", "VFX & Motion Graphics", "Interviews with VFX supervisors and studio shot breakdowns.", &["vfx", "film", "interviews"]),
        ("VFXWorld", "https://www.vfxworld.com/?atype=articles&format=rss", "https://www.awn.com", "VFX & Motion Graphics", "Visual effects production features and animation industry coverage.", &["vfx", "animation", "industry"]),
        ("VFXNewswire", "https://www.vfxworld.com/?atype=news&format=rss", "https://www.awn.com", "VFX & Motion Graphics", "Breaking visual effects studio and pipeline announcements.", &["vfx", "news", "studios"]),
        ("Allan McKay Podcast", "https://www.allanmckay.com/feed/", "https://www.allanmckay.com", "VFX & Motion Graphics", "VFX supervisor career insights, studio interviews, and FX workflows.", &["podcast", "vfx", "career"]),
        ("Corridor Crew", "https://www.youtube.com/feeds/videos.xml?channel_id=UCsn6cjffsvyOZCZxvGoJxGg", "https://www.youtube.com/channel/UCsn6cjffsvyOZCZxvGoJxGg", "VFX & Motion Graphics", "VFX Artists React, behind-the-scenes CG experiments, and film craft.", &["youtube", "vfx", "film"]),

        // --- Gaming & Interactive (Creators & Additional Flagships) ---
        ("Kotaku", "https://kotaku.com/rss", "https://kotaku.com", "Gaming & Interactive", "Video game news, culture, leaks, and industry reporting.", &["gaming", "culture", "news"]),
        ("PlayStation.Blog", "https://feeds.feedburner.com/PSBlog", "https://blog.playstation.com", "Gaming & Interactive", "Official PlayStation game announcements, trailers, and developer posts.", &["playstation", "gaming", "official"]),
        ("Steam News", "https://store.steampowered.com/feeds/news.xml", "https://store.steampowered.com/news/", "Gaming & Interactive", "Official Steam platform updates, sales, and major PC game releases.", &["steam", "pc", "gaming"]),
        ("Digital Foundry", "https://www.youtube.com/feeds/videos.xml?channel_id=UC9PBzalIcEQCsiIkq36PyUA", "https://www.youtube.com/channel/UC9PBzalIcEQCsiIkq36PyUA", "Gaming & Interactive", "Deep-dive graphics analysis, frame-rate benchmarks, and console/PC tech.", &["youtube", "gaming", "graphics"]),
        ("Gamers Nexus", "https://www.youtube.com/feeds/videos.xml?channel_id=UChIs72whgZI9w6d6FhwGGHA", "https://www.youtube.com/channel/UChIs72whgZI9w6d6FhwGGHA", "Gaming & Interactive", "Rigorous PC hardware reviews, GPU/CPU benchmarks, and investigative reporting.", &["youtube", "hardware", "pc"]),
        ("Skill Up", "https://www.youtube.com/feeds/videos.xml?channel_id=UCZ7AeeVbyslLM_8-nVy2B8Q", "https://www.youtube.com/channel/UCZ7AeeVbyslLM_8-nVy2B8Q", "Gaming & Interactive", "In-depth video game reviews and weekly gaming news roundups.", &["youtube", "gaming", "reviews"]),
        ("videogamedunkey", "https://www.youtube.com/feeds/videos.xml?channel_id=UCsvn_Po0SmunchJYOWpOxMg", "https://www.youtube.com/channel/UCsvn_Po0SmunchJYOWpOxMg", "Gaming & Interactive", "Comedic game reviews, critiques, and gaming culture commentary.", &["youtube", "gaming", "comedy"]),

        // --- Tech, AI, Software, Science & Space Creators & Subscribed Flagships ---
        ("Marques Brownlee (MKBHD)", "https://www.youtube.com/feeds/videos.xml?channel_id=UCBJycsmduvYEL83R_U4JriQ", "https://www.youtube.com/channel/UCBJycsmduvYEL83R_U4JriQ", "Tech & Gadgets", "High-production consumer tech reviews, smartphones, EVs, and gadgets.", &["youtube", "gadgets", "reviews"]),
        ("Linus Tech Tips", "https://www.youtube.com/feeds/videos.xml?channel_id=UCXuqSBlHAE6Xw-yeJA0Tunw", "https://www.youtube.com/channel/UCXuqSBlHAE6Xw-yeJA0Tunw", "Tech & Gadgets", "PC builds, consumer electronics, server builds, and tech experiments.", &["youtube", "hardware", "gadgets"]),
        ("9to5Mac", "https://9to5mac.com/feed/", "https://9to5mac.com", "Tech & Gadgets", "Breaking Apple news, macOS/iOS coverage, and hardware rumors.", &["apple", "gadgets", "news"]),
        ("MacRumors", "https://www.macrumors.com/macrumors.xml", "https://www.macrumors.com", "Tech & Gadgets", "Apple product rumors, buyer's guides, and macOS software updates.", &["apple", "mac", "gadgets"]),
        ("AppleInsider", "https://appleinsider.com/rss/news", "https://appleinsider.com", "Tech & Gadgets", "Apple hardware reviews, industry analysis, and developer news.", &["apple", "reviews", "gadgets"]),
        ("TechRadar", "https://www.techradar.com/rss", "https://www.techradar.com", "Tech & Gadgets", "Consumer electronics news, buying guides, and hands-on gadget reviews.", &["gadgets", "reviews", "tech"]),
        ("New Atlas", "https://feeds.feedburner.com/GizmagEmergingTechnologyMagazine", "https://newatlas.com", "Tech & Gadgets", "Emerging technology, science breakthroughs, EVs, and industrial design.", &["innovation", "science", "gadgets"]),
        ("Boing Boing", "https://boingboing.net/feed", "https://boingboing.net", "Tech & Gadgets", "Eclectic internet culture, gadgets, sci-fi, and digital rights.", &["culture", "tech", "curiosities"]),
        ("Slashdot", "https://rss.slashdot.org/Slashdot/slashdot", "https://slashdot.org", "Tech & Gadgets", "Classic community-curated news for nerds, Linux, and computing.", &["community", "tech", "linux"]),
        ("Fireship", "https://www.youtube.com/feeds/videos.xml?channel_id=UCsBjURrPoezykLs9EqgamOA", "https://www.youtube.com/channel/UCsBjURrPoezykLs9EqgamOA", "Programming & Software", "High-intensity code reports, 100-second explainers, and dev news.", &["youtube", "programming", "ai"]),
        ("The Register", "https://www.theregister.com/headlines.atom", "https://www.theregister.com", "Programming & Software", "Biting enterprise IT, cloud, security, and systems journalism.", &["enterprise", "systems", "news"]),
        ("Golang Weekly", "https://golangweekly.com/rss", "https://golangweekly.com", "Programming & Software", "Weekly curated Go libraries, articles, and ecosystem news.", &["golang", "weekly", "newsletter"]),
        ("Applied Go", "https://appliedgo.net/index.xml", "https://appliedgo.net", "Programming & Software", "Practical Go programming tutorials, concurrency, and architecture.", &["golang", "tutorials", "programming"]),
        ("Standard C++", "https://isocpp.org/blog/rss", "https://isocpp.org/blog", "Programming & Software", "Official ISO C++ committee news, articles, and conference talks.", &["cpp", "systems", "programming"]),
        ("Planet Python", "https://planetpython.org/rss20.xml", "https://planetpython.org", "Programming & Software", "Aggregated technical posts from across the Python developer community.", &["python", "community", "programming"]),
        ("Visual Studio Blog", "https://devblogs.microsoft.com/visualstudio/feed/", "https://devblogs.microsoft.com/visualstudio/", "Programming & Software", "Official Microsoft Visual Studio, C++, .NET, and developer tooling updates.", &["microsoft", "devtools", "programming"]),
        ("Two Minute Papers", "https://www.youtube.com/feeds/videos.xml?channel_id=UCbfYPyITQ-7l4upoX8nvctg", "https://www.youtube.com/channel/UCbfYPyITQ-7l4upoX8nvctg", "AI & Machine Learning", "Accessible visual breakdowns of the latest AI, graphics, and physics papers.", &["youtube", "ai", "papers"]),
        ("Lex Fridman", "https://www.youtube.com/feeds/videos.xml?channel_id=UCSHZKyawb77ixDdsGog4iWA", "https://www.youtube.com/channel/UCSHZKyawb77ixDdsGog4iWA", "AI & Machine Learning", "Long-form interviews on AI, robotics, science, and engineering.", &["youtube", "podcast", "ai"]),
        ("Microsoft Research Blog", "https://www.microsoft.com/en-us/research/feed/", "https://www.microsoft.com/en-us/research/blog/", "AI & Machine Learning", "Foundational AI, systems, and computing research from Microsoft Research.", &["research", "ai", "systems"]),
        ("Veritasium", "https://www.youtube.com/feeds/videos.xml?channel_id=UCHnyfMqiRRG1u-2MsSQLbXA", "https://www.youtube.com/channel/UCHnyfMqiRRG1u-2MsSQLbXA", "Science & Research", "Physics, engineering, and counterintuitive science documentaries.", &["youtube", "science", "physics"]),
        ("Mark Rober", "https://www.youtube.com/feeds/videos.xml?channel_id=UCY1kMZp36IQSyNx_9h4mpCg", "https://www.youtube.com/channel/UCY1kMZp36IQSyNx_9h4mpCg", "Science & Research", "Former NASA engineer building wild mechanical inventions and experiments.", &["youtube", "engineering", "science"]),
        ("3Blue1Brown", "https://www.youtube.com/feeds/videos.xml?channel_id=UCYO_jab_esuFRV4b17AJtAw", "https://www.youtube.com/channel/UCYO_jab_esuFRV4b17AJtAw", "Science & Research", "Visual mathematics, neural networks, and deep intuitive explainers.", &["youtube", "math", "science"]),
        ("ScienceDaily Top Science", "https://www.sciencedaily.com/rss/top/science.xml", "https://www.sciencedaily.com", "Science & Research", "Daily summaries of peer-reviewed breakthroughs across all sciences.", &["science", "research", "daily"]),
        ("Phys.org", "https://phys.org/rss-feed/", "https://phys.org", "Science & Research", "Physics, nanotechnology, earth science, and technology research wire.", &["physics", "science", "research"]),
        ("Scientific American", "https://rss.sciam.com/ScientificAmerican-Global", "https://www.scientificamerican.com", "Science & Research", "Authoritative science reporting, essays, and space/medicine coverage.", &["science", "journalism", "research"]),
        ("Kurzgesagt – In a Nutshell", "https://www.youtube.com/feeds/videos.xml?channel_id=UCsXVk37bltHxD1rDPwtNM8Q", "https://www.youtube.com/channel/UCsXVk37bltHxD1rDPwtNM8Q", "Space & Astronomy", "Animated deep dives on astrophysics, space, biology, and the future.", &["youtube", "space", "science"]),
        ("Everyday Astronaut", "https://www.youtube.com/feeds/videos.xml?channel_id=UC6uKrU_WqJ1R2HMTY3LIx5Q", "https://www.youtube.com/channel/UC6uKrU_WqJ1R2HMTY3LIx5Q", "Space & Astronomy", "Rocket engineering, Starship launches, and spaceflight explainers.", &["youtube", "rockets", "space"]),
        ("Scott Manley", "https://www.youtube.com/feeds/videos.xml?channel_id=UCxzC4EngIsMrPmbm6Nxvb-A", "https://www.youtube.com/channel/UCxzC4EngIsMrPmbm6Nxvb-A", "Space & Astronomy", "Orbital mechanics, launch analyses, and aerospace history.", &["youtube", "space", "aerospace"]),
        ("New Scientist Space", "https://www.newscientist.com/subject/space/feed/", "https://www.newscientist.com/subject/space/", "Space & Astronomy", "Astronomy discoveries, planetary missions, and cosmology news.", &["space", "astronomy", "science"]),
        ("The Atlantic", "https://www.theatlantic.com/feed/all/", "https://www.theatlantic.com", "World & Breaking News", "Long-form journalism on politics, tech, society, and global affairs.", &["journalism", "longform", "world"]),
        ("CNN World", "https://rss.cnn.com/rss/edition_world.rss", "https://www.cnn.com/world", "World & Breaking News", "Global breaking news and international dispatches from CNN.", &["world", "breaking", "news"]),
        ("Fox News Latest", "https://moxie.foxnews.com/google-publisher/latest.xml", "https://www.foxnews.com", "World & Breaking News", "Breaking U.S. and world headlines from Fox News.", &["us", "breaking", "news"]),
        ("NewsNation", "https://www.newsnationnow.com/feed/", "https://www.newsnationnow.com", "World & Breaking News", "National and breaking news coverage from NewsNation.", &["us", "breaking", "news"]),
        ("Deutsche Welle World", "https://rss.dw.com/rdf/rss-en-world", "https://www.dw.com/english/", "World & Breaking News", "European and global news reporting from Germany's international broadcaster.", &["world", "europe", "news"]),

        // --- Gaming & Interactive ---
        ("Rock Paper Shotgun", "https://www.rockpapershotgun.com/feed", "https://www.rockpapershotgun.com", "Gaming & Interactive", "PC gaming news, reviews, and indie spotlights.", &["pc", "gaming", "indie"]),
        ("Polygon", "https://www.polygon.com/rss/index.xml", "https://www.polygon.com", "Gaming & Interactive", "Video games, tabletop, entertainment, and game culture.", &["gaming", "culture", "reviews"]),
        ("PC Gamer", "https://www.pcgamer.com/rss/", "https://www.pcgamer.com", "Gaming & Interactive", "PC game reviews, hardware guides, and industry news.", &["pc", "gaming", "hardware"]),
        ("Eurogamer", "https://www.eurogamer.net/feed", "https://www.eurogamer.net", "Gaming & Interactive", "Game reviews, Digital Foundry tech analysis, and news.", &["reviews", "gaming", "tech"]),
        ("IGN All", "https://feeds.ign.com/ign/all", "https://www.ign.com", "Gaming & Interactive", "Gaming trailers, reviews, guides, and entertainment news.", &["gaming", "trailers", "reviews"]),
        ("Game Developer", "https://www.gamedeveloper.com/rss.xml", "https://www.gamedeveloper.com", "Gaming & Interactive", "Game design postmortems, graphics engineering, and dev news.", &["gamedev", "design", "postmortems"]),
        ("Aftermath", "https://aftermath.site/feed", "https://aftermath.site", "Gaming & Interactive", "Worker-owned journalism on games, studios, and internet culture.", &["gaming", "independent", "culture"]),

        // --- Sports ---
        ("ESPN Top News", "https://www.espn.com/espn/rss/news", "https://www.espn.com", "Sports", "Breaking sports headlines across NFL, NBA, MLB, and global leagues.", &["sports", "breaking", "espn"]),
        ("BBC Sport", "https://feeds.bbci.co.uk/sport/rss.xml", "https://www.bbc.com/sport", "Sports", "Football, Formula 1, tennis, cricket, and international sport.", &["football", "f1", "global"]),
        ("The Guardian Sport", "https://www.theguardian.com/uk/sport/rss", "https://www.theguardian.com/sport", "Sports", "Long-form sports journalism, football, and live analysis.", &["football", "analysis", "sport"]),
        ("Defector", "https://defector.com/feed", "https://defector.com", "Sports", "Independent sports and culture writing with sharp wit.", &["sports", "culture", "independent"]),
        ("Motorsport.com", "https://www.motorsport.com/rss/all/news/", "https://www.motorsport.com", "Sports", "Formula 1, MotoGP, WEC, and global racing coverage.", &["f1", "racing", "motorsport"]),
        ("Cyclingnews", "https://www.cyclingnews.com/feeds/all", "https://www.cyclingnews.com", "Sports", "Pro peloton races, bike tech, and cycling culture.", &["cycling", "racing", "gear"]),

        // --- Food & Cooking ---
        ("Serious Eats", "https://www.seriouseats.com/feed", "https://www.seriouseats.com", "Food & Cooking", "Food science, rigorously tested recipes, and kitchen gear.", &["recipes", "food-science", "cooking"]),
        ("Smitten Kitchen", "https://smittenkitchen.com/feed/", "https://smittenkitchen.com", "Food & Cooking", "Approachable, fearless home cooking and baking recipes.", &["baking", "home-cooking", "recipes"]),
        ("Bon Appétit", "https://www.bonappetit.com/feed/rss", "https://www.bonappetit.com", "Food & Cooking", "Recipes, restaurant culture, and culinary stories.", &["restaurants", "recipes", "culinary"]),
        ("David Lebovitz", "https://www.davidlebovitz.com/feed/", "https://www.davidlebovitz.com", "Food & Cooking", "Pastry, French baking, and Paris food dispatches.", &["pastry", "paris", "baking"]),
        ("Minimalist Baker", "https://minimalistbaker.com/feed/", "https://minimalistbaker.com", "Food & Cooking", "Simple, flavorful recipes requiring 10 ingredients or less.", &["simple", "recipes", "baking"]),
        ("Eater", "https://www.eater.com/rss/index.xml", "https://www.eater.com", "Food & Cooking", "Restaurant openings, dining culture, and food journalism.", &["restaurants", "dining", "culture"]),

        // --- Travel & Outdoors ---
        ("Nomadic Matt", "https://www.nomadicmatt.com/travel-blog/feed/", "https://www.nomadicmatt.com", "Travel & Outdoors", "Practical independent travel guides and budget tips.", &["travel", "guides", "budget"]),
        ("Atlas Obscura", "https://www.atlasobscura.com/feeds/latest", "https://www.atlasobscura.com", "Travel & Outdoors", "Wondrous, hidden places and curious travel stories worldwide.", &["curiosities", "places", "culture"]),
        ("Outside Online", "https://www.outsideonline.com/feed/", "https://www.outsideonline.com", "Travel & Outdoors", "Hiking, climbing, endurance adventure, and outdoor gear.", &["outdoors", "adventure", "gear"]),
        ("Bikepacking.com", "https://bikepacking.com/feed/", "https://bikepacking.com", "Travel & Outdoors", "Backcountry routes, bike expeditions, and ultralight gear.", &["bikepacking", "routes", "outdoors"]),
        ("The Points Guy", "https://thepointsguy.com/feed/", "https://thepointsguy.com", "Travel & Outdoors", "Airlines, aviation news, hotels, and travel rewards.", &["aviation", "airlines", "travel"]),
        ("SectionHiker", "https://sectionhiker.com/feed/", "https://sectionhiker.com", "Travel & Outdoors", "Backpacking gear reviews, trail skills, and hiking guides.", &["hiking", "backpacking", "gear"]),
    ];

    const FEATURED_TITLES: &[&str] = &[
        "Ars Technica",
        "The Verge",
        "Wired",
        "404 Media",
        "Simon Willison's Weblog",
        "OpenAI News",
        "Google DeepMind Blog",
        "Hugging Face Blog",
        "Lobsters",
        "Zed Blog",
        "Fireship",
        "Marques Brownlee (MKBHD)",
        "Linus Tech Tips",
        "Digital Foundry",
        "Gamers Nexus",
        "Skill Up",
        "Eurogamer",
        "Rock Paper Shotgun",
        "PC Gamer",
        "80 Level",
        "BlenderNation",
        "Blender Guru",
        "Houdini (SideFX)",
        "Corridor Crew",
        "fxguide",
        "Entagma",
        "Pitchfork News",
        "Rolling Stone",
        "Rick Beato",
        "Andrew Huang",
        "theneedledrop",
        "Synthtopia",
        "Variety",
        "The Hollywood Reporter",
        "IndieWire",
        "Veritasium",
        "Kurzgesagt – In a Nutshell",
        "Everyday Astronaut",
        "Scott Manley",
        "3Blue1Brown",
        "NASA Breaking News",
        "The Guardian World",
        "BBC World News",
        "The Atlantic",
        "The Hacker News",
        "Hackaday",
    ];

    let mut seen_urls = HashSet::new();
    let mut out = Vec::with_capacity(rows.len());
    for (idx, (title, url, site, cat, desc, tags)) in rows.iter().enumerate() {
        let norm = url.trim_end_matches('/').to_ascii_lowercase();
        if !seen_urls.insert(norm) {
            continue;
        }
        let tags_vec: Vec<String> = tags.iter().map(|t| (*t).to_string()).collect();
        let source_kind = CatalogSourceKind::infer_from_url(url, &tags_vec);
        let featured = FEATURED_TITLES.iter().any(|t| t.eq_ignore_ascii_case(title));
        let popularity: u8 = if featured {
            94
        } else if source_kind == CatalogSourceKind::YouTube {
            88
        } else {
            80
        };
        out.push(CatalogEntry {
            id: (idx + 1) as i64,
            title: (*title).into(),
            url: (*url).into(),
            site_url: (*site).into(),
            category: (*cat).into(),
            description: (*desc).into(),
            tags: tags_vec,
            source: "curated".into(),
            verified: true,
            source_kind,
            featured,
            popularity,
        });
    }
    out
}

struct CommunityOpmlSource {
    id: &'static str,
    default_category: &'static str,
    default_tags: &'static [&'static str],
    url: &'static str,
}

const COMMUNITY_OPML_SOURCES: &[CommunityOpmlSource] = &[
    CommunityOpmlSource {
        id: "engineering-blogs",
        default_category: "Programming & Software",
        default_tags: &["engineering", "tech-blogs"],
        url: "https://raw.githubusercontent.com/kilimchoi/engineering-blogs/master/engineering_blogs.opml",
    },
    CommunityOpmlSource {
        id: "awesome-tech-rss",
        default_category: "Tech & Gadgets",
        default_tags: &["tech", "blogs"],
        url: "https://raw.githubusercontent.com/tuan3w/awesome-tech-rss/main/feeds.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Tech & Gadgets",
        default_tags: &["tech"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Tech.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "World & Breaking News",
        default_tags: &["news", "world"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/News.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Programming & Software",
        default_tags: &["programming"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Programming.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Science & Research",
        default_tags: &["science"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Science.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Business & Leadership",
        default_tags: &["business", "economy"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Business%20%26%20Economy.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Gaming & Interactive",
        default_tags: &["gaming"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Gaming.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Sports",
        default_tags: &["sports"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Sports.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Food & Cooking",
        default_tags: &["food", "cooking"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Food.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Travel & Outdoors",
        default_tags: &["travel"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Travel.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Design & Typography",
        default_tags: &["design", "ux"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/UI%20-%20UX.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Startups & Venture",
        default_tags: &["startups"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Startups.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Space & Astronomy",
        default_tags: &["space", "astronomy"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Space.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Film, TV & Streaming",
        default_tags: &["movies", "film"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Movies.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Music & Audio",
        default_tags: &["music"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Music.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Books, Essays & Ideas",
        default_tags: &["books", "reading"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Books.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Photography & Visual Arts",
        default_tags: &["photography"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Photography.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Architecture & Interiors",
        default_tags: &["architecture"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Architecture.opml",
    },
    CommunityOpmlSource {
        id: "awesome-rss",
        default_category: "Finance & Investing",
        default_tags: &["finance", "investing"],
        url: "https://raw.githubusercontent.com/plenaryapp/awesome-rss-feeds/master/recommended/with_category/Personal%20finance.opml",
    },
];

/// Fetches all free open-source community OPML directories in parallel and returns
/// `(deduplicated_entries, sources_succeeded, sources_failed)`.
pub fn fetch_community_directories() -> (Vec<CatalogEntry>, usize, usize) {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("Omafeeds/0.1 (+https://omarchy.org)")
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());

    let results: Vec<Option<Vec<CatalogEntry>>> = std::thread::scope(|s| {
        let handles: Vec<_> = COMMUNITY_OPML_SOURCES
            .iter()
            .map(|src| {
                let client = client.clone();
                s.spawn(move || {
                    let resp = client.get(src.url).send().ok()?;
                    if !resp.status().is_success() {
                        return None;
                    }
                    let body = resp.text().ok()?;
                    Some(parse_opml_catalog_entries(
                        &body,
                        src.default_category,
                        src.default_tags,
                        src.id,
                    ))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().ok().flatten()).collect()
    });

    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut succeeded = 0usize;
    let mut failed = 0usize;

    for res in results {
        match res {
            Some(list) => {
                succeeded += 1;
                for entry in list {
                    let norm = entry.url.trim_end_matches('/').to_lowercase();
                    if seen.insert(norm) {
                        entries.push(entry);
                    }
                }
            }
            None => failed += 1,
        }
    }

    (entries, succeeded, failed)
}

/// Parses an OPML 1.0/2.0 document into `CatalogEntry` items for the local feed directory cache.
pub fn parse_opml_catalog_entries(
    xml: &str,
    default_category: &str,
    default_tags: &[&str],
    source_id: &str,
) -> Vec<CatalogEntry> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let source = format!("directory:{source_id}");

    let mut push_outline = |e: &BytesStart<'_>| {
        let mut xml_url = None;
        let mut html_url = None;
        let mut title = None;
        let mut text = None;
        let mut description = None;

        for attr in e.attributes().flatten() {
            let key = String::from_utf8_lossy(attr.key.as_ref()).to_lowercase();
            let val = attr
                .unescape_value()
                .map(|v| v.trim().to_string())
                .unwrap_or_default();
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "xmlurl" => xml_url = Some(val),
                "htmlurl" => html_url = Some(val),
                "title" => title = Some(val),
                "text" => text = Some(val),
                "description" => description = Some(val),
                _ => {}
            }
        }

        let Some(url) = xml_url else { return };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return;
        }
        let norm = url.trim_end_matches('/').to_lowercase();
        if !seen.insert(norm) {
            return;
        }
        let name = title
            .or(text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());

        if is_junk_feed_url(&url, &name) {
            return;
        }

        let tags_vec: Vec<String> = default_tags.iter().map(|t| (*t).to_string()).collect();
        let source_kind = CatalogSourceKind::infer_from_url(&url, &tags_vec);
        out.push(CatalogEntry {
            id: 0,
            title: name,
            url,
            site_url: html_url.unwrap_or_default(),
            category: default_category.to_string(),
            description: description.unwrap_or_default(),
            tags: tags_vec,
            source: source.clone(),
            verified: false,
            source_kind,
            featured: false,
            popularity: 55,
        });
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e))
                if e.name().as_ref().eq_ignore_ascii_case(b"outline") =>
            {
                push_outline(e);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}
