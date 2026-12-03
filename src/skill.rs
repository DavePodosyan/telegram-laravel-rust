//! The agent skill that `telegram:install` writes to `.agents/skills/telegram-laravel/`.

pub(crate) struct SkillFile {
    pub path: &'static str,
    pub contents: &'static str,
    #[expect(dead_code, reason = "read by telegram:install")]
    pub executable: bool,
}

pub(crate) const FILES: [SkillFile; 2] = [
    SkillFile {
        path: "SKILL.md",
        contents: include_str!("../skill/SKILL.md"),
        executable: false,
    },
    SkillFile {
        path: "scripts/docs-path.sh",
        contents: include_str!("../skill/scripts/docs-path.sh"),
        executable: true,
    },
];
