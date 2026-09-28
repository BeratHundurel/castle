use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{StyledImage as _, prelude::FluentBuilder, *};

use runtime::AppRuntime;

use super::{
    BoardView,
    model::{BoardCardState, BoardListState, EntryAttachment},
};

mod view;

const ATTACHMENT_THUMBNAIL_WIDTH: u32 = 504;
const ATTACHMENT_THUMBNAIL_HEIGHT: u32 = 300;

struct CopiedAttachment {
    file_name: String,
    path: PathBuf,
}

type AttachmentPreviewSpec = (u32, PathBuf, PathBuf);
type AttachmentPreview = (u32, PathBuf);

impl BoardView {
    pub(super) fn add_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry_id) = self.entry_editing.dialog.entry_id else {
            return;
        };
        if entry_id > i32::MAX as u32 {
            return;
        }

        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });
        let app_runtime = cx.global::<AppRuntime>().clone();
        let db = app_runtime.store();
        let data_dir = app_runtime.data_dir_handle();
        let destination = attachment_directory(data_dir.as_path(), entry_id);

        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let copied = cx
                .background_executor()
                .spawn(async move { copy_attachments(paths, &destination) })
                .await;
            let mut errors = Vec::new();
            let copied = copied
                .into_iter()
                .filter_map(|result| match result {
                    Ok(attachment) => Some(attachment),
                    Err(error) => {
                        errors.push(error);
                        None
                    }
                })
                .collect::<Vec<_>>();

            if copied.is_empty() {
                if let Some(error) = errors.into_iter().next() {
                    cx.update(|window, cx| {
                        window.push_notification(Notification::error(error), cx);
                    })
                    .ok();
                }
                return;
            }

            let (file_names, paths_for_cleanup): (Vec<_>, Vec<_>) = copied
                .into_iter()
                .map(|attachment| (attachment.file_name, attachment.path))
                .unzip();
            let persistence = app_runtime
                .spawn_tokio(cx.background_executor(), async move {
                    storage::board::commands::create_attachments(&db, entry_id, file_names)
                        .await
                        .map(|attachments| {
                            attachments
                                .into_iter()
                                .map(EntryAttachment::from)
                                .collect::<Vec<_>>()
                        })
                })
                .await;

            match persistence {
                Ok(Ok(attachments)) => {
                    let count = attachments.len();
                    this.update_in(cx, |this, window, cx| {
                        if let Some(entry) = this
                            .data
                            .lists
                            .iter_mut()
                            .flat_map(|list| list.entries.iter_mut())
                            .find(|entry| entry.id == entry_id)
                        {
                            for attachment in &attachments {
                                if is_previewable_image(Path::new(attachment.file_name.as_ref())) {
                                    let original = attachment_path(
                                        data_dir.as_path(),
                                        attachment.entry_id,
                                        attachment.file_name.as_ref(),
                                    );
                                    let thumbnail = attachment_thumbnail_path(
                                        &attachment_directory(
                                            data_dir.as_path(),
                                            attachment.entry_id,
                                        ),
                                        attachment.file_name.as_ref(),
                                    );
                                    this.entry_editing.attachment_preview_paths.insert(
                                        attachment.id,
                                        if thumbnail.exists() {
                                            thumbnail
                                        } else {
                                            original
                                        },
                                    );
                                }
                            }
                            entry.attachments.extend(attachments);
                            this.emit_data_committed(cx, false);
                            cx.notify();
                        }
                        for error in errors.drain(..) {
                            window.push_notification(Notification::warning(error), cx);
                        }
                        window.push_notification(
                            Notification::success(format!(
                                "Attached {count} file{}",
                                if count == 1 { "" } else { "s" }
                            )),
                            cx,
                        );
                    })
                    .ok();
                }
                Ok(Err(error)) => {
                    cleanup_copies(cx.background_executor(), paths_for_cleanup).await;
                    cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("Could not save attachments: {error}")),
                            cx,
                        );
                    })
                    .ok();
                }
                Err(error) => {
                    cleanup_copies(cx.background_executor(), paths_for_cleanup).await;
                    cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("Attachment task failed: {error}")),
                            cx,
                        );
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub(super) fn delete_attachment(
        &mut self,
        attachment_id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self
            .data
            .lists
            .iter()
            .flat_map(|list| list.entries.iter())
            .flat_map(|entry| entry.attachments.iter())
            .find(|attachment| attachment.id == attachment_id)
            .cloned()
        else {
            return;
        };

        let app_runtime = cx.global::<AppRuntime>().clone();
        let db = app_runtime.store();
        let path = attachment_path(
            app_runtime.data_dir(),
            attachment.entry_id,
            attachment.file_name.as_ref(),
        );
        let thumbnail = attachment_thumbnail_path(
            &attachment_directory(app_runtime.data_dir(), attachment.entry_id),
            attachment.file_name.as_ref(),
        );

        cx.spawn_in(window, async move |this, cx| {
            let result = app_runtime
                .spawn_tokio(cx.background_executor(), async move {
                    storage::board::commands::delete_attachment(&db, attachment_id).await
                })
                .await;

            match result {
                Ok(Ok(_)) => {
                    let _ = cx
                        .background_executor()
                        .spawn(async move {
                            let _ = fs::remove_file(path);
                            let _ = fs::remove_file(thumbnail);
                        })
                        .await;
                    this.update_in(cx, |this, _, cx| {
                        if let Some(entry) = this
                            .data
                            .lists
                            .iter_mut()
                            .flat_map(|list| list.entries.iter_mut())
                            .find(|entry| entry.id == attachment.entry_id)
                        {
                            entry.attachments.retain(|item| item.id != attachment_id);
                            this.entry_editing
                                .attachment_preview_paths
                                .remove(&attachment_id);
                            this.emit_data_committed(cx, false);
                            cx.notify();
                        }
                    })
                    .ok();
                }
                Ok(Err(error)) => {
                    cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("Could not remove attachment: {error}")),
                            cx,
                        );
                    })
                    .ok();
                }
                Err(error) => {
                    cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("Attachment task failed: {error}")),
                            cx,
                        );
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub(super) fn open_attachment(
        &mut self,
        attachment_id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self
            .data
            .lists
            .iter()
            .flat_map(|list| list.entries.iter())
            .flat_map(|entry| entry.attachments.iter())
            .find(|attachment| attachment.id == attachment_id)
            .cloned()
        else {
            return;
        };

        let path = attachment_path(
            cx.global::<AppRuntime>().data_dir(),
            attachment.entry_id,
            attachment.file_name.as_ref(),
        );
        match document_export::file_url(&path) {
            Ok(url) => cx.open_url(&url),
            Err(error) => window.push_notification(
                Notification::error(format!("Could not open attachment: {error}")),
                cx,
            ),
        }
    }
}

impl BoardView {
    pub(super) fn prepare_attachment_previews(&mut self, entry_id: u32, cx: &mut Context<Self>) {
        let data_dir = cx.global::<AppRuntime>().data_dir();
        let generation = self.mutation.load_request.generation();
        let board_id = self.data.board_id;
        let attachments = attachment_preview_specs(&self.data.lists, data_dir, entry_id);

        self.entry_editing.attachment_preview_paths.clear();
        if attachments.is_empty() {
            return;
        }

        cx.spawn(async move |this, cx| {
            let (cached, pending) = cx
                .background_executor()
                .spawn(async move { partition_cached_attachment_previews(attachments) })
                .await;

            let still_open = this
                .update(cx, |this, cx| {
                    if !this.accepts_attachment_previews(entry_id, board_id, generation) {
                        return false;
                    }
                    this.entry_editing.attachment_preview_paths.extend(cached);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !still_open {
                return;
            }

            for (attachment_id, original, thumbnail) in pending {
                let preview = cx
                    .background_executor()
                    .spawn(async move {
                        ensure_attachment_thumbnail(&original, &thumbnail).unwrap_or(original)
                    })
                    .await;
                let still_open = this
                    .update(cx, |this, cx| {
                        if !this.accepts_attachment_previews(entry_id, board_id, generation) {
                            return false;
                        }
                        this.entry_editing
                            .attachment_preview_paths
                            .insert(attachment_id, preview);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !still_open {
                    break;
                }
            }
        })
        .detach();
    }

    fn accepts_attachment_previews(
        &self,
        entry_id: u32,
        board_id: Option<u32>,
        generation: u64,
    ) -> bool {
        self.data.board_id == board_id
            && self.mutation.load_request.generation() == generation
            && self.entry_editing.open
            && self.entry_editing.dialog.open
            && self.entry_editing.dialog.entry_id == Some(entry_id)
    }
}

fn attachment_preview_specs(
    cards: &[BoardListState],
    data_dir: &Path,
    entry_id: u32,
) -> Vec<AttachmentPreviewSpec> {
    cards
        .iter()
        .flat_map(|list| list.entries.iter())
        .find(|entry| entry.id == entry_id)
        .into_iter()
        .flat_map(|entry| entry.attachments.iter())
        .filter(|attachment| is_previewable_image(Path::new(attachment.file_name.as_ref())))
        .map(|attachment| {
            (
                attachment.id,
                attachment_path(data_dir, attachment.entry_id, attachment.file_name.as_ref()),
                attachment_thumbnail_path(
                    &attachment_directory(data_dir, attachment.entry_id),
                    attachment.file_name.as_ref(),
                ),
            )
        })
        .collect()
}

fn partition_cached_attachment_previews(
    previews: Vec<AttachmentPreviewSpec>,
) -> (Vec<AttachmentPreview>, Vec<AttachmentPreviewSpec>) {
    let mut cached = Vec::new();
    let mut pending = Vec::new();
    for (attachment_id, original, thumbnail) in previews {
        if thumbnail.is_file() {
            cached.push((attachment_id, thumbnail));
        } else {
            pending.push((attachment_id, original, thumbnail));
        }
    }
    (cached, pending)
}

pub(super) fn attachment_directory(data_dir: &Path, entry_id: u32) -> PathBuf {
    data_dir
        .join("attachments")
        .join("entries")
        .join(entry_id.to_string())
}

pub(super) fn attachment_path(data_dir: &Path, entry_id: u32, file_name: &str) -> PathBuf {
    attachment_directory(data_dir, entry_id).join(file_name)
}

async fn cleanup_copies(background: &gpui_kit::BackgroundExecutor, paths: Vec<PathBuf>) {
    let _ = background
        .spawn(async move {
            for path in paths {
                let _ = fs::remove_file(path);
            }
        })
        .await;
}

fn copy_attachments(
    paths: Vec<PathBuf>,
    destination: &Path,
) -> Vec<Result<CopiedAttachment, String>> {
    if let Err(error) = fs::create_dir_all(destination) {
        return vec![Err(format!(
            "Could not create attachment folder {}: {error}",
            destination.display()
        ))];
    }

    paths
        .into_iter()
        .map(|source| copy_attachment(&source, destination))
        .collect()
}

fn copy_attachment(source: &Path, destination: &Path) -> Result<CopiedAttachment, String> {
    let extension = normalized_attachment_extension(source)?;
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(sanitize_file_stem)
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "attachment".to_string());
    let metadata = fs::metadata(source)
        .map_err(|error| format!("Could not inspect {}: {error}", source.display()))?;
    if !metadata.is_file() {
        return Err(format!("Attachment is not a file: {}", source.display()));
    }
    let mut source_file = File::open(source)
        .map_err(|error| format!("Could not open {}: {error}", source.display()))?;
    let path = write_unique_file(destination, &stem, extension.as_deref(), move |file| {
        io::copy(&mut source_file, file).map(|_| ())
    })
    .map_err(|error| format!("Could not copy {}: {error}", source.display()))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "The attachment file name is not valid Unicode".to_string())?
        .to_string();

    if is_previewable_image(&path) {
        let thumbnail = attachment_thumbnail_path(destination, &file_name);
        let _ = ensure_attachment_thumbnail(&path, &thumbnail);
    }

    Ok(CopiedAttachment { file_name, path })
}

fn attachment_thumbnail_path(directory: &Path, file_name: &str) -> PathBuf {
    directory
        .join(".thumbnails")
        .join(format!("{file_name}.png"))
}

fn ensure_attachment_thumbnail(source: &Path, thumbnail: &Path) -> Result<PathBuf, String> {
    if thumbnail.is_file() {
        return Ok(thumbnail.to_path_buf());
    }

    let image = image::open(source)
        .map_err(|error| format!("Could not decode {}: {error}", source.display()))?;
    let preview = image.thumbnail(ATTACHMENT_THUMBNAIL_WIDTH, ATTACHMENT_THUMBNAIL_HEIGHT);
    let Some(directory) = thumbnail.parent() else {
        return Err("The attachment thumbnail path has no parent folder".to_string());
    };
    fs::create_dir_all(directory).map_err(|error| {
        format!(
            "Could not create attachment thumbnail folder {}: {error}",
            directory.display()
        )
    })?;

    let file_name = thumbnail
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "The attachment thumbnail name is not valid Unicode".to_string())?;
    let temporary = write_unique_file(directory, file_name, Some("tmp"), |file| {
        preview
            .write_to(file, image::ImageFormat::Png)
            .map_err(io::Error::other)
    })
    .map_err(|error| {
        format!(
            "Could not write thumbnail for {}: {error}",
            source.display()
        )
    })?;

    match fs::rename(&temporary, thumbnail) {
        Ok(()) => Ok(thumbnail.to_path_buf()),
        Err(_) if thumbnail.is_file() => {
            let _ = fs::remove_file(temporary);
            Ok(thumbnail.to_path_buf())
        }
        Err(error) => {
            let _ = fs::remove_file(temporary);
            Err(format!(
                "Could not finish thumbnail for {}: {error}",
                source.display()
            ))
        }
    }
}

fn write_unique_file<F>(
    directory: &Path,
    stem: &str,
    extension: Option<&str>,
    writer: F,
) -> io::Result<PathBuf>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let mut writer = Some(writer);
    let mut suffix = 1usize;
    loop {
        let file_name = if suffix == 1 {
            attachment_file_name(stem, extension)
        } else {
            attachment_file_name(&format!("{stem}-{suffix}"), extension)
        };
        let path = directory.join(file_name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let Some(writer) = writer.take() else {
                    return Err(io::Error::other("attachment writer was already used"));
                };
                if let Err(error) = writer(&mut file) {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                suffix = suffix.saturating_add(1);
            }
            Err(error) => return Err(error),
        }
    }
}

fn attachment_file_name(stem: &str, extension: Option<&str>) -> String {
    match extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.to_string(),
    }
}

fn normalized_attachment_extension(path: &Path) -> Result<Option<String>, String> {
    if let Some(extension) = normalized_image_extension(path) {
        return Ok(Some(extension.to_string()));
    }
    let Some(extension) = path.extension() else {
        return Ok(None);
    };
    let extension = extension.to_string_lossy();
    if extension.is_empty() {
        return Ok(None);
    }
    if extension.len() > 64 {
        return Err(format!(
            "File extension is too long to attach safely: {}",
            path.display()
        ));
    }

    let mut sanitized = String::with_capacity(extension.len());
    let mut previous_was_separator = false;
    for character in extension.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_' | '+') {
            sanitized.push(character.to_ascii_lowercase());
            previous_was_separator = false;
        } else if !previous_was_separator {
            sanitized.push('-');
            previous_was_separator = true;
        }
    }
    if !extension.chars().any(char::is_alphanumeric) {
        return Err(format!(
            "File extension cannot be preserved safely: {}",
            path.display()
        ));
    }
    Ok(Some(sanitized))
}

fn is_previewable_image(path: &Path) -> bool {
    normalized_image_extension(path).is_some()
}

fn normalized_image_extension(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png.extension()),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg.extension()),
        "webp" => Some(ImageFormat::Webp.extension()),
        "gif" => Some(ImageFormat::Gif.extension()),
        "svg" => Some(ImageFormat::Svg.extension()),
        "bmp" => Some(ImageFormat::Bmp.extension()),
        "tif" | "tiff" => Some(ImageFormat::Tiff.extension()),
        "ico" => Some(ImageFormat::Ico.extension()),
        "pnm" | "pbm" | "pgm" | "ppm" => Some(ImageFormat::Pnm.extension()),
        _ => None,
    }
}

fn sanitize_file_stem(stem: &str) -> String {
    let mut sanitized = String::with_capacity(stem.len());
    let mut previous_was_separator = false;
    for character in stem.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            sanitized.push(character);
            previous_was_separator = false;
        } else if !previous_was_separator {
            sanitized.push('-');
            previous_was_separator = true;
        }
    }
    sanitized.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use image::GenericImageView as _;

    use super::{
        ATTACHMENT_THUMBNAIL_HEIGHT, ATTACHMENT_THUMBNAIL_WIDTH, attachment_preview_specs,
        attachment_thumbnail_path, copy_attachments, ensure_attachment_thumbnail,
        is_previewable_image, normalized_attachment_extension, normalized_image_extension,
        partition_cached_attachment_previews, sanitize_file_stem,
    };
    use crate::model::{BoardCardState, BoardListState, EntryAttachment};

    #[test]
    fn accepts_supported_images_case_insensitively() {
        assert_eq!(
            normalized_image_extension(Path::new("photo.JPEG")),
            Some("jpg")
        );
        assert_eq!(normalized_image_extension(Path::new("notes.txt")), None);
        assert_eq!(
            normalized_attachment_extension(Path::new("budget.CSV")),
            Ok(Some("csv".to_string()))
        );
        assert_eq!(
            normalized_attachment_extension(Path::new("source.C++")),
            Ok(Some("c++".to_string()))
        );
        assert_eq!(
            normalized_attachment_extension(Path::new("README")),
            Ok(None)
        );
        assert!(
            normalized_attachment_extension(Path::new("source.???"))
                .is_err_and(|error| error.contains("extension"))
        );
        let long_extension = format!("source.{}", "x".repeat(65));
        assert!(
            normalized_attachment_extension(Path::new(&long_extension))
                .is_err_and(|error| error.contains("too long"))
        );
    }

    #[test]
    fn sanitizes_attachment_names() {
        assert_eq!(
            sanitize_file_stem("Board capture (final)"),
            "Board-capture-final"
        );
    }

    #[test]
    fn copies_non_image_attachments_without_creating_thumbnails() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source").join("Budget plan.CSV");
        std::fs::create_dir_all(
            source
                .parent()
                .ok_or_else(|| anyhow::anyhow!("missing parent"))?,
        )?;
        std::fs::write(&source, b"year,amount\n2026,42\n")?;
        let destination = directory.path().join("attachments");

        let results = copy_attachments(vec![source], &destination);
        let attachment = results
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("no copy result"))?
            .map_err(anyhow::Error::msg)?;

        assert_eq!(attachment.file_name, "Budget-plan.csv");
        assert_eq!(std::fs::read(&attachment.path)?, b"year,amount\n2026,42\n");
        assert!(!is_previewable_image(&attachment.path));
        assert!(!attachment_thumbnail_path(&destination, &attachment.file_name).exists());
        Ok(())
    }

    #[test]
    fn thumbnail_caps_decoded_attachment_memory_without_touching_original() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("large-board-image.png");
        image::DynamicImage::new_rgb8(1_600, 1_200).save(&source)?;
        let original_bytes = std::fs::read(&source)?;
        let thumbnail = attachment_thumbnail_path(directory.path(), "large-board-image.png");

        ensure_attachment_thumbnail(&source, &thumbnail).map_err(anyhow::Error::msg)?;

        let preview = image::open(&thumbnail)?;
        assert!(preview.width() <= ATTACHMENT_THUMBNAIL_WIDTH);
        assert!(preview.height() <= ATTACHMENT_THUMBNAIL_HEIGHT);
        assert!(
            u64::from(preview.width()) * u64::from(preview.height()) * 4
                <= u64::from(ATTACHMENT_THUMBNAIL_WIDTH)
                    * u64::from(ATTACHMENT_THUMBNAIL_HEIGHT)
                    * 4
        );
        assert_eq!(std::fs::read(&source)?, original_bytes);
        assert_eq!(image::open(&source)?.dimensions(), (1_600, 1_200));
        Ok(())
    }

    #[test]
    fn thumbnail_work_is_limited_to_the_open_card() {
        let entry = |id, attachment_id, file_name: &'static str| BoardCardState {
            id,
            title: "Entry".into(),
            description: "".into(),
            card_id: 1,
            position: 0,
            start_on: None,
            due_on: None,
            completed_at: None,
            cancelled_at: None,
            archived: false,
            reminder_enabled: false,
            labels: vec![],
            checklist_items: vec![],
            attachments: vec![
                EntryAttachment {
                    id: attachment_id,
                    entry_id: id,
                    file_name: file_name.into(),
                },
                EntryAttachment {
                    id: attachment_id + 1,
                    entry_id: id,
                    file_name: "budget.csv".into(),
                },
            ],
            related_notes: vec![],
        };
        let cards = vec![BoardListState {
            id: 1,
            title: "List".into(),
            board_id: 1,
            position: 0,
            workflow_role: storage::board::ListWorkflowRole::Neutral,
            entries: vec![entry(10, 100, "open.png"), entry(20, 200, "closed.png")],
        }];

        let specs = attachment_preview_specs(&cards, Path::new("data"), 10);

        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].0, 100);
        assert!(specs[0].1.ends_with("open.png"));
    }

    #[test]
    fn cached_attachment_previews_do_not_wait_for_missing_thumbnails() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let cached_thumbnail = directory.path().join("cached.png");
        std::fs::write(&cached_thumbnail, b"cached")?;
        let missing_thumbnail = directory.path().join("missing.png");
        let specs = vec![
            (
                1,
                directory.path().join("first.jpg"),
                cached_thumbnail.clone(),
            ),
            (
                2,
                directory.path().join("second.jpg"),
                missing_thumbnail.clone(),
            ),
        ];

        let (cached, pending) = partition_cached_attachment_previews(specs);

        assert_eq!(cached, vec![(1, cached_thumbnail)]);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, 2);
        assert_eq!(pending[0].2, missing_thumbnail);
        Ok(())
    }
}
