use super::{LayerTarget, Offer, Run, Session, State, Ticket, ToolGrant, pin};
use craft_plugin_review::track_data::{Destination, Import, Source, Track};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq)]
struct Input {
    follow: Option<super::Follow>,
    target: LayerTarget,
    path: PathBuf,
}

pub struct TrackPreview {
    offer: Offer,
    path: PathBuf,
    data: Import,
    pins: Vec<pin::Quad>,
    grant: ToolGrant<Input>,
    ticket: Ticket,
}

#[derive(Clone, PartialEq)]
struct Output {
    target: LayerTarget,
    path: PathBuf,
    digest: String,
}

#[derive(Clone, PartialEq)]
struct Bake {
    input: Input,
    digest: String,
    destination: Destination,
}

pub struct TrackExport {
    output: Output,
    grant: ToolGrant<Output>,
    ticket: Ticket,
}

impl Offer {
    fn destination(&self) -> Result<Destination, String> {
        let rate = self.target.project.comp(self.target.comp).ok_or("Missing composition.")?.frame_rate;
        Ok(Destination {
            size: self.size,
            rate: [rate.num, rate.den],
            first: rate.frame_at(self.times.first().ok_or("Missing source time.")?.0),
            available: self.limit(),
            stabilize: self.stabilize,
        })
    }
}

impl Run {
    fn capture(&self) -> Result<Track, String> {
        let State::Review { solve, keys, .. } = &self.state else { return Err("Finish tracking first.".into()) };
        let dest = self.offer.destination()?;
        let source = Source { size: dest.size, origin: self.region.origin, crop: self.region.size, rate: dest.rate, first: dest.first };
        let track = Track::capture(source, solve, keys)?;
        if track.pins(dest)? != self.pins()? {
            return Err("Exported corners differ from the reviewed solve.".into());
        }
        Ok(track)
    }
}

impl TrackPreview {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn digest(&self) -> &str {
        self.data.digest()
    }
    pub fn track(&self) -> &Track {
        self.data.track()
    }
    pub fn pins(&self) -> &[pin::Quad] {
        &self.pins
    }
}

impl TrackExport {
    pub fn path(&self) -> &Path {
        &self.output.path
    }
    pub fn digest(&self) -> &str {
        &self.output.digest
    }
}

impl Session {
    pub fn preview_track_file(&self, offer: Offer, path: &Path) -> Result<TrackPreview, String> {
        self.check_tracking(&offer)?;
        let input = Input { follow: offer.follow, target: offer.target.clone(), path: path.to_owned() };
        let grant = self.plugin_review.enable_tool(&offer.tool, input.clone())?;
        let ticket = grant.begin(&self.plugin_review, &input)?;
        let data = Track::open(path)?;
        let pins = data.track().pins(offer.destination()?)?;
        grant.check(&self.plugin_review, &input)?;
        Ok(TrackPreview { offer, path: input.path, data, pins, grant, ticket })
    }

    pub fn apply_track_file(&mut self, preview: TrackPreview) -> Result<(), String> {
        self.check_tracking(&preview.offer)?;
        let input = Input { follow: preview.offer.follow, target: self.scene_target()?, path: preview.path };
        preview.grant.check(&self.plugin_review, &input)?;
        let bake = Bake { input: input.clone(), digest: preview.data.digest().to_owned(), destination: preview.offer.destination()? };
        let grant = self.plugin_review.enable_tool(&preview.offer.tool, bake.clone())?;
        let ticket = grant.begin(&self.plugin_review, &bake)?;
        let digest = Track::open(&input.path)?.digest().to_owned();
        if digest != bake.digest {
            return Err("Track file changed. Preview it again.".into());
        }
        preview.grant.finish(&self.plugin_review, &input, &preview.ticket)?;
        let current = self.track_output(preview.offer.follow.is_some())?;
        let input = Input { target: current.target.clone(), follow: current.follow, path: input.path };
        grant.finish(&self.plugin_review, &Bake { input, digest, destination: current.destination()? }, &ticket)?;
        self.bake_tracking(&preview.offer, preview.pins)
    }

    pub fn review_track_export(&self, run: &Run, path: &Path) -> Result<TrackExport, String> {
        self.check_tracking_run(run)?;
        if !path.is_absolute() || path.file_name().is_none() || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            return Err("Choose a new track file.".into());
        }
        let digest = format!("{:x}", Sha256::digest(run.capture()?.write()?));
        let output = Output { target: run.offer.target.clone(), path: output_path(path)?, digest };
        let grant = self.plugin_review.enable_tool(&run.offer.tool, output.clone())?;
        let ticket = grant.begin(&self.plugin_review, &output)?;
        Ok(TrackExport { output, grant, ticket })
    }

    pub fn save_track_file(&self, run: &Run, export: TrackExport) -> Result<String, String> {
        self.check_tracking_run(run)?;
        let track = run.capture()?;
        let current = Output { target: self.scene_target()?, path: output_path(&export.output.path)?, digest: format!("{:x}", Sha256::digest(track.write()?)) };
        export.grant.finish(&self.plugin_review, &current, &export.ticket)?;
        track.save(&current.path)
    }
}

fn output_path(path: &Path) -> Result<PathBuf, String> {
    let folder = path.parent().ok_or("Choose a destination folder.")?.canonicalize().map_err(|e| e.to_string())?;
    Ok(folder.join(path.file_name().ok_or("Choose a new track file.")?))
}
