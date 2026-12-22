//! Live embedded SWFs reach Ruffle as bytes, without their containing URL.
use super::{DirPlayer, cast_lib::CastMemberRef};
use url::Url;

pub(crate) fn embedded_base(player: &DirPlayer, member: &CastMemberRef) -> String {
    let cast_file = player
        .movie
        .cast_manager
        .get_cast_or_null(member.cast_lib as u32)
        .map(|cast| cast.file_name.as_str())
        .unwrap_or_default();
    base_directory(cast_file, player.net_manager.base_path.as_ref())
        .map(String::from)
        .unwrap_or_default()
}

fn base_directory(cast_file: &str, movie_base: Option<&Url>) -> Option<Url> {
    if !cast_file.is_empty() {
        let cast = Url::options().base_url(movie_base).parse(cast_file);
        if let Ok(directory) = cast.and_then(|file| file.join(".")) {
            return Some(directory);
        }
    }
    movie_base.and_then(|base| base.join(".").ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_media_uses_containing_movie_or_external_cast_directory() {
        let movie = Url::parse("https://archive.example/games/movie/").unwrap();
        for (cast, expected) in [
            ("", "https://archive.example/games/movie/music.mp3"),
            (
                "demo.dcr?ref=1#start",
                "https://archive.example/games/movie/music.mp3",
            ),
            (
                "../casts/ui.cct",
                "https://archive.example/games/casts/music.mp3",
            ),
            (
                "https://cdn.example/path/ui.cct",
                "https://cdn.example/path/music.mp3",
            ),
        ] {
            let base = base_directory(cast, Some(&movie)).unwrap();
            assert_eq!(base.join("music.mp3").unwrap().as_str(), expected);
        }
    }

    #[test]
    fn missing_or_opaque_sources_keep_the_existing_fallback() {
        assert!(base_directory("", None).is_none());
        assert!(base_directory("relative.cct", None).is_none());
        let movie = Url::parse("https://archive.example/games/movie/").unwrap();
        assert_eq!(base_directory("data:,abc", Some(&movie)), Some(movie));
        let absolute = "https://cdn.example/only/cast.cct";
        assert_eq!(
            base_directory(absolute, None).unwrap().as_str(),
            "https://cdn.example/only/"
        );
    }
}
