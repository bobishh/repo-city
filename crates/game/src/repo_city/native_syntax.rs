//! Repaint the current wall when an on-demand grammar finishes loading.
use super::*;
use repo_world::{Blob, File};

struct Document {
    path: String,
    before: Option<Blob>,
    after: Option<Blob>,
    showing_before: bool,
    source: String,
}

impl Document {
    fn matches(&self, file: &File, explorer: &Explorer) -> bool {
        self.path == file.path
            && self.before == file.before
            && self.after == file.after
            && self.showing_before == explorer.before
            && self.source == explorer.source
    }
}

struct Colors {
    document: Document,
    source: Vec<syntax::Line>,
    comparison: Option<[Vec<syntax::Line>; 2]>,
}

#[derive(Default)]
pub(super) struct Pending(Option<native_github::Job<Colors>>);

pub(super) fn refresh(
    repo: Res<Repo>,
    mut explorer: ResMut<Explorer>,
    mut listing: ResMut<listing::Listing>,
    mut pending: Local<Pending>,
) {
    let Some(file) = repo.0.files.get(explorer.selected) else {
        return;
    };
    if let Some(result) = pending.0.as_ref().and_then(native_github::Job::take) {
        pending.0 = None;
        if let Ok(colors) = result
            && colors.document.matches(file, &explorer)
        {
            explorer.source_layout.recolor(&colors.source);
            explorer.blame_layout.recolor(&colors.source);
            explorer.highlighted = colors.source;
            if let Some([before, after]) = colors.comparison {
                let Explorer {
                    comparison,
                    diff_layout,
                    ..
                } = &mut *explorer;
                if let Some(diff) = comparison {
                    diff.before = before;
                    diff.after = after;
                    diff_layout.recolor(diff);
                }
            }
            explorer.syntax_version = syntax::generation(&file.path);
            explorer.rebuild = true;
            listing.recolor();
        }
    }
    if pending.0.is_some() || syntax::generation(&file.path) == explorer.syntax_version {
        return;
    }
    let document = Document {
        path: file.path.clone(),
        before: file.before.clone(),
        after: file.after.clone(),
        showing_before: explorer.before,
        source: explorer.source.clone(),
    };
    let comparison = explorer
        .comparison
        .as_ref()
        .map(|diff| [diff.before.clone(), diff.after.clone()]);
    pending.0 = Some(native_github::Job::spawn(move || {
        let source = syntax::highlight(&document.path, &document.source);
        let comparison = comparison.map(|sides| {
            sides.map(|mut lines| {
                let mut source = String::new();
                for line in &lines {
                    source.push_str(&line.text);
                    source.push('\n');
                }
                for (line, styled) in lines
                    .iter_mut()
                    .zip(syntax::highlight(&document.path, &source))
                {
                    line.spans = styled.spans;
                }
                lines
            })
        });
        Ok(Colors {
            document,
            source,
            comparison,
        })
    }));
}
