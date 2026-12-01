pub const REPO_SLUG: &str = "lxxp7/open-pop";

#[cfg(test)]
mod tests {
    use super::REPO_SLUG;

    #[test]
    fn slug_is_real_and_matches_manifest_and_release_script() {
        assert!(!REPO_SLUG.contains("OWNER"));
        let url = format!("https://github.com/{REPO_SLUG}");
        assert!(include_str!("../../../Cargo.toml").contains(&format!("\"{url}\"")));
        assert!(include_str!("../../../scripts/make-release.sh")
            .contains(&format!("REPO_SLUG=\"{REPO_SLUG}\"")));
    }
}
