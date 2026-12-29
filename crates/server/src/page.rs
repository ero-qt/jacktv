use axum::{
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../web/dist/"]
// lets debug builds compile without the page because Clippy and editors don't need it
#[cfg_attr(debug_assertions, allow_missing = true)]
struct PageFiles;

pub(crate) async fn show_file(uri: Uri) -> Response {
    let path = match uri.path() {
        "/" => "index.html",
        path => path.trim_start_matches('/'),
    };

    PageFiles::get(path).map_or_else(
        || StatusCode::NOT_FOUND.into_response(),
        |file| {
            let content_type = file.metadata.mimetype().to_owned();

            ([(header::CONTENT_TYPE, content_type)], file.data).into_response()
        },
    )
}
