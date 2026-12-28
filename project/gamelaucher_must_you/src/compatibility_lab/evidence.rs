//! Compatibility evidence inspection, validation, outcome and audit export.
use super::*;

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "tif", "tiff",
];
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi"];
const AUDIO_EXTENSIONS: &[&str] = &["wav", "mp3", "ogg", "oga", "opus", "flac", "m4a", "aac"];

pub const fn accepted_evidence_kinds(
    stage_id: CompatibilityLabStageId,
) -> &'static [CompatibilityLabEvidenceKind] {
    match stage_id {
        CompatibilityLabStageId::FirstFrame
        | CompatibilityLabStageId::NormalExit
        | CompatibilityLabStageId::SecondLaunch => &[
            CompatibilityLabEvidenceKind::Image,
            CompatibilityLabEvidenceKind::Video,
        ],
        CompatibilityLabStageId::Input => &[CompatibilityLabEvidenceKind::Video],
        CompatibilityLabStageId::Audio => &[
            CompatibilityLabEvidenceKind::Audio,
            CompatibilityLabEvidenceKind::Video,
        ],
        _ => &[],
    }
}

pub const fn evidence_requirement_label(stage_id: CompatibilityLabStageId) -> &'static str {
    match stage_id {
        CompatibilityLabStageId::FirstFrame => {
            "游戏画面截图（PNG/JPG/WebP，至少 320×240）或同一段录屏（MP4/MOV/WebM/MKV/AVI）"
        }
        CompatibilityLabStageId::Input => {
            "能证明操作响应的录屏（MP4/MOV/WebM/MKV/AVI），静态截图无法证明输入响应"
        }
        CompatibilityLabStageId::Audio => {
            "真实录音（WAV/MP3/OGG/FLAC/M4A/AAC）或带声音的录屏，并勾选“确实听到声音”的人工确认；观察说明只是补充，不能代替该确认"
        }
        CompatibilityLabStageId::NormalExit => {
            "退出后的截图或覆盖退出过程的录屏，且必须晚于对应的一次生产派发"
        }
        CompatibilityLabStageId::SecondLaunch => "第二次启动的截图或录屏，且必须晚于第二次生产派发",
        _ => "该阶段不需要人工证据",
    }
}

fn accepted_kind_label(stage_id: CompatibilityLabStageId) -> String {
    accepted_evidence_kinds(stage_id)
        .iter()
        .map(|kind| kind.as_str())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn extension_for(path: &str) -> String {
    Path::new(path.trim())
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn probe_evidence_artifact(path: &str) -> CompatibilityLabEvidenceReport {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return CompatibilityLabEvidenceReport::rejected("证据文件路径为空");
    }
    let file_path = Path::new(trimmed);
    let metadata = match fs::metadata(file_path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => {
            return CompatibilityLabEvidenceReport::rejected(format!("证据文件不存在：{trimmed}"));
        }
        Err(_) => {
            return CompatibilityLabEvidenceReport::rejected(format!("证据文件不存在：{trimmed}"));
        }
    };
    let length = metadata.len();
    if length < MINIMUM_ARTIFACT_BYTES {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "证据文件过小，无法作为真实画面或录音：{}（{length} 字节）",
            file_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    }
    let mut file = match File::open(file_path) {
        Ok(file) => file,
        Err(error) => {
            return CompatibilityLabEvidenceReport::rejected(format!(
                "无法读取证据文件 {}：{error}",
                file_path.display()
            ));
        }
    };
    let mut head = [0_u8; 64];
    let head_length = match file.read(&mut head) {
        Ok(read) => read,
        Err(error) => {
            return CompatibilityLabEvidenceReport::rejected(format!(
                "无法读取证据文件头 {}：{error}",
                file_path.display()
            ));
        }
    };
    let Some(report) = probe_artifact(&mut file, file_path, length, &head[..head_length]) else {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "证据文件不是可校验的图片、视频或音频容器：{}",
            file_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    };
    report
}

fn dispatch_times(run: &CompatibilityLabRun) -> Vec<OffsetDateTime> {
    let mut times = run
        .observations
        .iter()
        .filter(|observation| {
            observation.signal == Some(CompatibilityLabAutomatedSignal::LaunchDispatched)
                && observation.status == CompatibilityLabStageStatus::Satisfied
        })
        .map(|observation| observation.recorded_at)
        .collect::<Vec<_>>();
    times.sort();
    times
}

pub fn validate_manual_evidence(
    stage_id: CompatibilityLabStageId,
    observation: &CompatibilityLabObservation,
    run: &CompatibilityLabRun,
) -> CompatibilityLabEvidenceReport {
    if !stage_id.requires_manual_observation() {
        return CompatibilityLabEvidenceReport::rejected("不是人工观察阶段");
    }
    if !observation.is_manual() || observation.stage_id != Some(stage_id) {
        return CompatibilityLabEvidenceReport::rejected("观察记录与阶段不匹配");
    }
    if observation.run_id != run.id || observation.session_id != run.session_id {
        return CompatibilityLabEvidenceReport::rejected("观察记录不属于本次运行会话");
    }
    if observation.recorded_at < run.started_at {
        return CompatibilityLabEvidenceReport::rejected("观察记录时间早于本次运行开始时间");
    }
    let dispatch_times = dispatch_times(run);
    let dispatch_index = if stage_id == CompatibilityLabStageId::SecondLaunch {
        1
    } else {
        0
    };
    let Some(anchor) = dispatch_times.get(dispatch_index).copied() else {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "缺少第 {} 次生产路径派发的真实记录",
            dispatch_index + 1
        ));
    };
    let floor = if anchor > run.started_at {
        anchor
    } else {
        run.started_at
    };
    if observation.recorded_at < floor {
        return CompatibilityLabEvidenceReport::rejected("观察记录早于对应的生产派发时间");
    }
    let earliest = floor - TimeDuration::seconds(EVIDENCE_TIMESTAMP_TOLERANCE_SECONDS);
    let Some(path) = observation.evidence_path.as_deref() else {
        return CompatibilityLabEvidenceReport::rejected("通过的人工观察没有记录证据文件");
    };
    if !observation.has_evidence_recorded() {
        return CompatibilityLabEvidenceReport::rejected("通过的人工观察没有记录证据文件");
    }
    if is_lab_owned_evidence_path(path, run) {
        return CompatibilityLabEvidenceReport::rejected("证据不能是本次运行自己导出的审计文件");
    }
    let report = probe_evidence_artifact(path);
    if !report.is_valid {
        return report;
    }
    if Some(report.bytes) != observation.evidence_bytes {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "证据文件在记录后被替换：记录 {} 字节，当前 {} 字节",
            observation.evidence_bytes.unwrap_or(0),
            report.bytes
        ));
    }
    let modified_at = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .map(OffsetDateTime::from);
    let Some(modified_at) = modified_at else {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "无法读取证据文件时间戳：{}",
            Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    };
    if modified_at < earliest {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "证据文件早于本次运行或对应的生产派发，属于旧证据：{}",
            Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    }
    let accepted = accepted_evidence_kinds(stage_id);
    let Some(kind) = report.kind else {
        return CompatibilityLabEvidenceReport::rejected("证据容器缺少可识别类型");
    };
    if !accepted.contains(&kind) {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "{} 需要 {} 证据，当前是 {}：{}",
            stage_id.label(),
            accepted_kind_label(stage_id),
            kind.as_str(),
            Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
    }
    if stage_id == CompatibilityLabStageId::Audio && !observation.audio_heard {
        return CompatibilityLabEvidenceReport::rejected(
            "音频阶段需要人工明确勾选“确实听到声音”，观察说明不能代替该确认",
        );
    }
    report
}

pub fn evidence_audit(run: &CompatibilityLabRun) -> Vec<CompatibilityLabEvidenceAudit> {
    let mut audits = Vec::new();
    let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
    for stage_id in CompatibilityLabStageId::MANUAL_OBSERVATION_STAGES {
        let Some(observation) = run.manual_observation_for(stage_id) else {
            continue;
        };
        if observation.status != CompatibilityLabStageStatus::Satisfied {
            continue;
        }
        let report = validate_manual_evidence(stage_id, observation, run);
        let index = audits.len();
        audits.push(CompatibilityLabEvidenceAudit {
            stage_id,
            observation: observation.clone(),
            report,
        });
        let current = &audits[index];
        if !current.report.is_valid
            || current.report.kind == Some(CompatibilityLabEvidenceKind::Video)
        {
            continue;
        }
        let Some(path) = current.observation.evidence_path.as_deref() else {
            continue;
        };
        let Some(path_key) = normalized_path_key(Path::new(path)) else {
            continue;
        };
        let key = format!(
            "{path_key}|{}",
            current.observation.evidence_bytes.unwrap_or(0)
        );
        owners.entry(key).or_default().push(index);
    }
    for indexes in owners.values() {
        if indexes.len() < 2 {
            continue;
        }
        let labels = indexes
            .iter()
            .map(|index| audits[*index].stage_id.label())
            .collect::<Vec<_>>()
            .join("、");
        for index in indexes.iter().skip(1) {
            let audit = &mut audits[*index];
            audit.report = CompatibilityLabEvidenceReport::rejected(format!(
                "同一份静态证据被复用于多个阶段：{labels}；静态截图或录音只能证明一个阶段，除了一整段录屏"
            ));
        }
    }
    audits
}

pub fn evidence_problems(run: &CompatibilityLabRun) -> Vec<String> {
    evidence_audit(run)
        .into_iter()
        .filter(|audit| !audit.report.is_valid)
        .map(|audit| format!("{}：{}", audit.stage_id.label(), audit.report.reason))
        .collect()
}

pub fn evaluate_outcome(run: &CompatibilityLabRun) -> CompatibilityLabOutcome {
    if run
        .stages
        .iter()
        .any(|stage| stage.status == CompatibilityLabStageStatus::Failed)
    {
        return CompatibilityLabOutcome::Failed;
    }
    for stage in &run.stages {
        if stage.status == CompatibilityLabStageStatus::Satisfied {
            continue;
        }
        if stage.status == CompatibilityLabStageStatus::NotRequired
            && stage.id.allows_not_required()
        {
            continue;
        }
        return CompatibilityLabOutcome::Incomplete;
    }
    for stage_id in CompatibilityLabStageId::MANUAL_OBSERVATION_STAGES {
        let Some(observation) = run.manual_observation_for(stage_id) else {
            return CompatibilityLabOutcome::Incomplete;
        };
        if observation.status != CompatibilityLabStageStatus::Satisfied {
            return CompatibilityLabOutcome::Incomplete;
        }
    }
    if !evidence_problems(run).is_empty() {
        return CompatibilityLabOutcome::Incomplete;
    }
    CompatibilityLabOutcome::Passed
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EvidenceExportDocument {
    schema_version: u32,
    kind: &'static str,
    run_id: String,
    session_id: String,
    #[serde(with = "rfc3339_utc")]
    started_at: OffsetDateTime,
    #[serde(with = "rfc3339_utc")]
    exported_at: OffsetDateTime,
    outcome: CompatibilityLabOutcome,
    dispatch_count: u32,
    platform: String,
    abi: String,
    engine_id: String,
    engine_label: String,
    game_path: String,
    game_title: String,
    start_file: String,
    runtime_component_id: Option<String>,
    runtime_version: String,
    remote_runtime_version: Option<String>,
    stages: Vec<CompatibilityLabStage>,
    automated_signals: Vec<Value>,
    manual_observations: Vec<Value>,
}

fn evidence_validation_json(
    run: &CompatibilityLabRun,
    observation: &CompatibilityLabObservation,
) -> Value {
    let Some(stage_id) = observation.stage_id else {
        return json!({"validated": false});
    };
    if observation.status != CompatibilityLabStageStatus::Satisfied {
        return json!({"validated": false});
    }
    let report = validate_manual_evidence(stage_id, observation, run);
    json!({
        "validated": report.is_valid,
        "kind": report.kind.map(CompatibilityLabEvidenceKind::as_str),
        "width": report.width,
        "height": report.height,
        "bytes": report.bytes,
        "requirement": evidence_requirement_label(stage_id),
        "reason": if report.is_valid { None } else { Some(report.reason) },
    })
}

pub(super) fn build_evidence_export_document(
    run: &CompatibilityLabRun,
    exported_at: OffsetDateTime,
) -> CompatibilityLabResult<EvidenceExportDocument> {
    let automated_signals = run
        .automated_observations()
        .into_iter()
        .map(|observation| {
            let mut value = serde_json::to_value(observation).map_err(|error| {
                CompatibilityLabError::Persistence(format!("无法序列化自动信号：{error}"))
            })?;
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "observationSource".into(),
                    Value::String("automatedSignal".into()),
                );
            }
            Ok(value)
        })
        .collect::<CompatibilityLabResult<Vec<_>>>()?;
    let manual_observations = run
        .manual_observations()
        .into_iter()
        .map(|observation| {
            let mut value = serde_json::to_value(observation).map_err(|error| {
                CompatibilityLabError::Persistence(format!("无法序列化人工观察：{error}"))
            })?;
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "observationSource".into(),
                    Value::String("manualObserved".into()),
                );
                object.insert(
                    "evidenceValidation".into(),
                    evidence_validation_json(run, observation),
                );
            }
            Ok(value)
        })
        .collect::<CompatibilityLabResult<Vec<_>>>()?;
    Ok(EvidenceExportDocument {
        schema_version: COMPATIBILITY_LAB_SCHEMA_VERSION,
        kind: COMPATIBILITY_LAB_EVIDENCE_KIND,
        run_id: run.id.clone(),
        session_id: run.session_id.clone(),
        started_at: run.started_at,
        exported_at,
        outcome: evaluate_outcome(run),
        dispatch_count: run.dispatch_count,
        platform: run.platform.clone(),
        abi: run.abi.clone(),
        engine_id: run.engine_id.clone(),
        engine_label: run.engine_label.clone(),
        game_path: run.game_path.clone(),
        game_title: run.game_title.clone(),
        start_file: run.start_file.clone(),
        runtime_component_id: run.runtime_component_id.clone(),
        runtime_version: run.runtime_version.clone(),
        remote_runtime_version: run.remote_runtime_version.clone(),
        stages: run.stages.clone(),
        automated_signals,
        manual_observations,
    })
}

fn starts_with(data: &[u8], magic: &[u8]) -> bool {
    data.len() >= magic.len() && &data[..magic.len()] == magic
}

fn ascii(data: &[u8], offset: usize, length: usize) -> &str {
    let Some(bytes) = data.get(offset..offset.saturating_add(length)) else {
        return "";
    };
    std::str::from_utf8(bytes).unwrap_or("")
}

fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u16_be(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64_be(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        data.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn read_slice_at(file: &mut File, offset: u64, length: usize, file_length: u64) -> Option<Vec<u8>> {
    let end = offset.checked_add(u64::try_from(length).ok()?)?;
    if end > file_length {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buffer = vec![0_u8; length];
    file.read_exact(&mut buffer).ok()?;
    Some(buffer)
}

fn probe_artifact(
    file: &mut File,
    path: &Path,
    length: u64,
    head: &[u8],
) -> Option<CompatibilityLabEvidenceReport> {
    if head.len() < 12 {
        return None;
    }
    let extension = extension_for(&path.to_string_lossy());
    if starts_with(head, &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
        || starts_with(head, &[0xFF, 0xD8, 0xFF])
        || starts_with(head, b"GIF8")
        || starts_with(head, b"BM")
        || starts_with(head, &[0x49, 0x49, 0x2A, 0x00])
        || starts_with(head, &[0x4D, 0x4D, 0x00, 0x2A])
    {
        return Some(image_report(file, length, &extension));
    }
    if &head[..4] == b"RIFF" {
        let form = &head[8..12];
        if form == b"WEBP" {
            return Some(image_report(file, length, &extension));
        }
        if form == b"WAVE" {
            return Some(audio_report(length, &extension, validate_wav(file, length)));
        }
        if form == b"AVI " {
            return Some(avi_report(file, length, &extension));
        }
    }
    if starts_with(head, &[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(ebml_report(file, length, &extension));
    }
    if &head[4..8] == b"ftyp" {
        return Some(iso_bmff_report(file, length, &extension));
    }
    if &head[..4] == b"OggS" {
        return Some(audio_report(length, &extension, validate_ogg(file, length)));
    }
    if &head[..4] == b"fLaC" {
        return Some(audio_report(
            length,
            &extension,
            validate_flac(file, length),
        ));
    }
    if starts_with(head, b"ID3") {
        return Some(audio_report(length, &extension, validate_mp3(file, length)));
    }
    if head[0] == 0xFF && (head[1] & 0xF6) == 0xF0 {
        return Some(audio_report(length, &extension, validate_aac(file, length)));
    }
    if head[0] == 0xFF && (head[1] & 0xE0) == 0xE0 {
        return Some(audio_report(length, &extension, validate_mp3(file, length)));
    }
    None
}

fn image_report(file: &mut File, length: u64, extension: &str) -> CompatibilityLabEvidenceReport {
    match image_dimensions(file) {
        Ok((width, height)) => validated_report(
            CompatibilityLabEvidenceKind::Image,
            extension,
            length,
            IMAGE_EXTENSIONS,
            Some(width),
            Some(height),
            0,
        ),
        Err(_) => CompatibilityLabEvidenceReport::rejected("图片容器无法解码，不是真实截图"),
    }
}

fn image_dimensions(file: &mut File) -> Result<(u32, u32), String> {
    let header =
        read_slice_at(file, 0, 8, u64::MAX).ok_or_else(|| "unreadable image".to_owned())?;
    if header.starts_with(&[0x49, 0x49, 0x2A, 0x00]) {
        return tiff_dimensions(file, false);
    }
    if header.starts_with(&[0x4D, 0x4D, 0x00, 0x2A]) {
        return tiff_dimensions(file, true);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let reader = ImageReader::new(BufReader::new(&mut *file))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    reader.into_dimensions().map_err(|error| error.to_string())
}

fn tiff_dimensions(file: &mut File, big_endian: bool) -> Result<(u32, u32), String> {
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let header =
        read_slice_at(file, 0, 8, length).ok_or_else(|| "TIFF header truncated".to_owned())?;
    let ifd_offset = if big_endian {
        read_u32_be(&header, 4)
    } else {
        read_u32_le(&header, 4)
    }
    .ok_or_else(|| "TIFF IFD offset missing".to_owned())? as u64;
    let count_bytes = read_slice_at(file, ifd_offset, 2, length)
        .ok_or_else(|| "TIFF IFD truncated".to_owned())?;
    let entry_count = if big_endian {
        read_u16_be(&count_bytes, 0)
    } else {
        read_u16_le(&count_bytes, 0)
    }
    .ok_or_else(|| "TIFF IFD count missing".to_owned())? as usize;
    if entry_count == 0 || entry_count > 4096 {
        return Err("TIFF IFD entry count invalid".into());
    }
    let entries = read_slice_at(file, ifd_offset + 2, entry_count.saturating_mul(12), length)
        .ok_or_else(|| "TIFF entries truncated".to_owned())?;
    let mut width = None;
    let mut height = None;
    for entry in entries.chunks_exact(12) {
        let tag = if big_endian {
            read_u16_be(entry, 0)
        } else {
            read_u16_le(entry, 0)
        };
        let field_type = if big_endian {
            read_u16_be(entry, 2)
        } else {
            read_u16_le(entry, 2)
        };
        let value = match (field_type, big_endian) {
            (Some(3), true) => read_u16_be(entry, 8).map(u32::from),
            (Some(3), false) => read_u16_le(entry, 8).map(u32::from),
            (Some(4), true) => read_u32_be(entry, 8),
            (Some(4), false) => read_u32_le(entry, 8),
            _ => None,
        };
        match tag {
            Some(256) => width = value,
            Some(257) => height = value,
            _ => {}
        }
    }
    match (width, height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => Ok((width, height)),
        _ => Err("TIFF dimensions missing".into()),
    }
}

fn audio_report(
    length: u64,
    extension: &str,
    validation: Result<(), String>,
) -> CompatibilityLabEvidenceReport {
    if let Err(reason) = validation {
        return CompatibilityLabEvidenceReport::rejected(reason);
    }
    validated_report(
        CompatibilityLabEvidenceKind::Audio,
        extension,
        length,
        AUDIO_EXTENSIONS,
        None,
        None,
        0,
    )
}

fn validate_wav(file: &mut File, length: u64) -> Result<(), String> {
    let header = read_slice_at(file, 0, 12, length).ok_or_else(|| "WAV 文件头不完整".to_owned())?;
    let riff_size = read_u32_le(&header, 4).ok_or_else(|| "WAV RIFF 长度缺失".to_owned())? as u64;
    let riff_end = riff_size
        .checked_add(8)
        .ok_or_else(|| "WAV RIFF 长度溢出".to_owned())?;
    if riff_end < 12 || riff_end > length {
        return Err("WAV RIFF 长度超出文件".into());
    }
    let mut offset = 12_u64;
    let mut found_format = false;
    let mut found_data = false;
    let mut chunks = 0;
    while offset + 8 <= riff_end && chunks < 4096 {
        chunks += 1;
        let chunk_header =
            read_slice_at(file, offset, 8, length).ok_or_else(|| "WAV 块头不完整".to_owned())?;
        let chunk_size = read_u32_le(&chunk_header, 4).unwrap_or(0) as u64;
        let payload = offset + 8;
        let end = payload
            .checked_add(chunk_size)
            .ok_or_else(|| "WAV 块长度溢出".to_owned())?;
        if end > riff_end || end > length {
            return Err("WAV 块长度超出文件".into());
        }
        if &chunk_header[..4] == b"fmt " {
            if chunk_size < 16 {
                return Err("WAV fmt 块过短".into());
            }
            let format = read_slice_at(file, payload, 16, length)
                .ok_or_else(|| "WAV fmt 块不完整".to_owned())?;
            let audio_format = read_u16_le(&format, 0).unwrap_or(0);
            let channels = read_u16_le(&format, 2).unwrap_or(0);
            let sample_rate = read_u32_le(&format, 4).unwrap_or(0);
            let bits_per_sample = read_u16_le(&format, 14).unwrap_or(0);
            if audio_format == 0 || channels == 0 || sample_rate == 0 || bits_per_sample == 0 {
                return Err("WAV 音频格式参数无效".into());
            }
            found_format = true;
        } else if &chunk_header[..4] == b"data" {
            if chunk_size == 0 {
                return Err("WAV data 块为空".into());
            }
            found_data = true;
        }
        offset = end + (chunk_size & 1);
    }
    if found_format && found_data {
        Ok(())
    } else {
        Err("WAV 缺少有效的 fmt 或 data 块".into())
    }
}

fn validate_flac(file: &mut File, length: u64) -> Result<(), String> {
    let magic = read_slice_at(file, 0, 4, length).ok_or_else(|| "FLAC 文件头不完整".to_owned())?;
    if &magic != b"fLaC" {
        return Err("FLAC 文件头不合法".into());
    }
    let mut offset = 4_u64;
    let mut saw_stream_info = false;
    let mut terminated = false;
    for _ in 0..128 {
        let block_header = read_slice_at(file, offset, 4, length)
            .ok_or_else(|| "FLAC 元数据块不完整".to_owned())?;
        let last = block_header[0] & 0x80 != 0;
        let block_type = block_header[0] & 0x7F;
        let block_length = ((block_header[1] as u64) << 16)
            | ((block_header[2] as u64) << 8)
            | block_header[3] as u64;
        let payload = offset + 4;
        let end = payload
            .checked_add(block_length)
            .ok_or_else(|| "FLAC 元数据长度溢出".to_owned())?;
        if end > length {
            return Err("FLAC 元数据块超出文件".into());
        }
        if block_type == 0 {
            if block_length != 34 {
                return Err("FLAC STREAMINFO 长度无效".into());
            }
            let info = read_slice_at(file, payload, 34, length)
                .ok_or_else(|| "FLAC STREAMINFO 不完整".to_owned())?;
            let sample_rate = (u32::from(info[10]) << 12)
                | (u32::from(info[11]) << 4)
                | (u32::from(info[12]) >> 4);
            let channels = ((info[12] >> 1) & 0x07) + 1;
            let bits_per_sample = ((u32::from(info[12] & 1) << 4) | u32::from(info[13] >> 4)) + 1;
            if sample_rate == 0 || channels == 0 || bits_per_sample < 4 {
                return Err("FLAC STREAMINFO 参数无效".into());
            }
            saw_stream_info = true;
        }
        offset = end;
        if last {
            terminated = true;
            break;
        }
    }
    if !saw_stream_info || !terminated || offset >= length {
        Err("FLAC 缺少 STREAMINFO 或音频帧".into())
    } else {
        Ok(())
    }
}

fn validate_ogg(file: &mut File, length: u64) -> Result<(), String> {
    let header = read_slice_at(file, 0, 27, length).ok_or_else(|| "OGG 页头不完整".to_owned())?;
    if &header[..4] != b"OggS" || header[4] != 0 {
        return Err("OGG 页头不合法".into());
    }
    let segments = header[26] as usize;
    let table =
        read_slice_at(file, 27, segments, length).ok_or_else(|| "OGG 分段表不完整".to_owned())?;
    let payload_length: u64 = table.iter().map(|value| u64::from(*value)).sum();
    let payload_start = 27 + segments as u64;
    if payload_start + payload_length > length || payload_length == 0 {
        return Err("OGG 首包长度超出文件".into());
    }
    let probe_length = payload_length.min(8) as usize;
    let probe = read_slice_at(file, payload_start, probe_length, length)
        .ok_or_else(|| "OGG 首包不完整".to_owned())?;
    let recognized = starts_with(&probe, &[0x01]) && ascii(&probe, 1, 6) == "vorbis"
        || starts_with(&probe, b"OpusHead")
        || starts_with(&probe, &[0x7F]) && ascii(&probe, 1, 4) == "FLAC";
    if !recognized {
        return Err("OGG 首包不是可识别的音频编码头".into());
    }
    Ok(())
}

fn valid_mpeg_header(header: &[u8]) -> bool {
    if header.len() < 4 || header[0] != 0xFF || header[1] & 0xE0 != 0xE0 {
        return false;
    }
    let version = (header[1] >> 3) & 0x03;
    let layer = (header[1] >> 1) & 0x03;
    let bitrate = (header[2] >> 4) & 0x0F;
    let sample_rate = (header[2] >> 2) & 0x03;
    version != 1 && layer != 0 && bitrate != 0 && bitrate != 15 && sample_rate != 3
}

fn validate_mp3(file: &mut File, length: u64) -> Result<(), String> {
    let mut start = 0_u64;
    let first = read_slice_at(file, 0, 10, length).unwrap_or_default();
    if first.len() == 10 && &first[..3] == b"ID3" {
        if first[6..10].iter().any(|byte| byte & 0x80 != 0) {
            return Err("MP3 ID3 标签长度无效".into());
        }
        let tag_size = ((first[6] as u64) << 21)
            | ((first[7] as u64) << 14)
            | ((first[8] as u64) << 7)
            | first[9] as u64;
        let footer = if first[5] & 0x10 != 0 { 10 } else { 0 };
        start = 10_u64
            .checked_add(tag_size)
            .and_then(|value| value.checked_add(footer))
            .ok_or_else(|| "MP3 ID3 标签长度溢出".to_owned())?;
        if start >= length {
            return Err("MP3 仅有 ID3 标签，没有音频帧".into());
        }
    }
    let scan_length = (length - start).min(4096) as usize;
    let scan = read_slice_at(file, start, scan_length.max(4), length)
        .ok_or_else(|| "MP3 帧头不完整".to_owned())?;
    if scan.windows(4).any(valid_mpeg_header) {
        Ok(())
    } else {
        Err("MP3 没有有效的 MPEG 音频帧".into())
    }
}

fn adts_frame_length(header: &[u8]) -> Option<usize> {
    if header.len() < 7 || header[0] != 0xFF || header[1] & 0xF6 != 0xF0 {
        return None;
    }
    let sample_index = (header[2] >> 2) & 0x0F;
    if sample_index == 15 {
        return None;
    }
    let channel_configuration = ((header[2] & 0x01) << 2) | (header[3] >> 6);
    if channel_configuration == 0 {
        return None;
    }
    let header_length = if header[1] & 0x01 == 0 { 7 } else { 9 };
    let frame_length = ((usize::from(header[3] & 0x03)) << 11)
        | (usize::from(header[4]) << 3)
        | usize::from(header[5] >> 5);
    (frame_length >= header_length).then_some(frame_length)
}

fn validate_aac(file: &mut File, length: u64) -> Result<(), String> {
    let mut offset = 0_u64;
    let mut frames = 0;
    while offset < length && frames < 4 {
        let remaining = length - offset;
        if remaining < 7 {
            let tail = read_slice_at(file, offset, remaining as usize, length).unwrap_or_default();
            if tail.len() <= 128 {
                break;
            }
            return Err("AAC 帧尾字节不足".into());
        }
        let header = read_slice_at(file, offset, 9, length)
            .or_else(|| read_slice_at(file, offset, 7, length))
            .ok_or_else(|| "AAC 帧头不完整".to_owned())?;
        let frame_length =
            adts_frame_length(&header).ok_or_else(|| "AAC 没有有效的 ADTS 音频帧".to_owned())?;
        if frame_length as u64 > remaining {
            return Err("AAC ADTS 帧长度超出文件".into());
        }
        offset += frame_length as u64;
        frames += 1;
    }
    if frames == 0 {
        Err("AAC 没有有效的 ADTS 音频帧".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
struct IsoBox {
    kind: [u8; 4],
    payload_start: u64,
    payload_end: u64,
}

fn boxes_in(file: &mut File, mut offset: u64, end: u64) -> Vec<IsoBox> {
    let mut boxes = Vec::new();
    while offset.checked_add(8).is_some_and(|value| value <= end) && boxes.len() < 512 {
        let Some(header) = read_slice_at(file, offset, 8, end) else {
            break;
        };
        let size32 = read_u32_be(&header, 0).unwrap_or(0);
        let kind = [header[4], header[5], header[6], header[7]];
        let mut header_length = 8_u64;
        let mut size = u64::from(size32);
        if size32 == 1 {
            let Some(large) = read_slice_at(file, offset + 8, 8, end) else {
                break;
            };
            let Some(large_size) = read_u64_be(&large, 0) else {
                break;
            };
            size = large_size;
            header_length = 16;
        } else if size32 == 0 {
            size = end.saturating_sub(offset);
        }
        if size < header_length {
            break;
        }
        let Some(box_end) = offset.checked_add(size) else {
            break;
        };
        if box_end > end {
            break;
        }
        let Some(payload_start) = offset.checked_add(header_length) else {
            break;
        };
        boxes.push(IsoBox {
            kind,
            payload_start,
            payload_end: box_end,
        });
        if box_end <= offset {
            break;
        }
        offset = box_end;
    }
    boxes
}

fn iso_video_size(file: &mut File, moov: IsoBox) -> Option<(u32, u32)> {
    for trak in boxes_in(file, moov.payload_start, moov.payload_end) {
        if &trak.kind != b"trak" {
            continue;
        }
        for child in boxes_in(file, trak.payload_start, trak.payload_end) {
            if &child.kind != b"tkhd" || child.payload_end.saturating_sub(child.payload_start) < 8 {
                continue;
            }
            let tail = read_slice_at(file, child.payload_end - 8, 8, child.payload_end)?;
            let width = read_u32_be(&tail, 0)? >> 16;
            let height = read_u32_be(&tail, 4)? >> 16;
            if width > 0 && height > 0 {
                return Some((width, height));
            }
        }
    }
    None
}

fn iso_bmff_report(
    file: &mut File,
    length: u64,
    extension: &str,
) -> CompatibilityLabEvidenceReport {
    let top = boxes_in(file, 0, length);
    let has_ftyp = top.iter().any(|entry| &entry.kind == b"ftyp");
    let moov = top.iter().copied().find(|entry| &entry.kind == b"moov");
    let media_bytes = top
        .iter()
        .filter(|entry| &entry.kind == b"mdat")
        .fold(0_u64, |total, entry| {
            total.saturating_add(entry.payload_end.saturating_sub(entry.payload_start))
        });
    let Some(moov) = moov else {
        return CompatibilityLabEvidenceReport::rejected("MP4/MOV 容器缺少 ftyp 或 moov 盒");
    };
    if !has_ftyp {
        return CompatibilityLabEvidenceReport::rejected("MP4/MOV 容器缺少 ftyp 或 moov 盒");
    }
    if media_bytes == 0 {
        return CompatibilityLabEvidenceReport::rejected("MP4/MOV 容器没有 mdat 媒体数据");
    }
    if let Some((width, height)) = iso_video_size(file, moov) {
        validated_report(
            CompatibilityLabEvidenceKind::Video,
            extension,
            length,
            VIDEO_EXTENSIONS,
            Some(width),
            Some(height),
            media_bytes,
        )
    } else {
        validated_report(
            CompatibilityLabEvidenceKind::Audio,
            extension,
            length,
            AUDIO_EXTENSIONS,
            None,
            None,
            0,
        )
    }
}

const MAXIMUM_AVI_READ: u64 = 262_144;

fn avi_report(file: &mut File, length: u64, extension: &str) -> CompatibilityLabEvidenceReport {
    let read_length = length.min(MAXIMUM_AVI_READ) as usize;
    let Some(data) = read_slice_at(file, 0, read_length, length) else {
        return CompatibilityLabEvidenceReport::rejected("AVI 文件头无法读取");
    };
    let Some(riff_size) = read_u32_le(&data, 4) else {
        return CompatibilityLabEvidenceReport::rejected("AVI RIFF 长度缺失");
    };
    let riff_size = riff_size as u64;
    let riff_end = riff_size.saturating_add(8);
    if riff_size < 4 || riff_end > length {
        return CompatibilityLabEvidenceReport::rejected("AVI RIFF 长度超出文件");
    }
    let mut width = None;
    let mut height = None;
    let mut media_bytes = 0_u64;
    let mut found_movi = false;
    let mut offset = 12_usize;
    let mut chunks = 0;
    while (offset as u64) + 8 <= riff_end.min(data.len() as u64) && chunks < 256 {
        chunks += 1;
        let Some(chunk_size) = read_u32_le(&data, offset + 4).map(u64::from) else {
            break;
        };
        let payload = offset + 8;
        let chunk_end = (payload as u64).saturating_add(chunk_size);
        if chunk_end > length || chunk_end > riff_end {
            return CompatibilityLabEvidenceReport::rejected("AVI 块长度超出文件");
        }
        if &data[offset..offset + 4] == b"LIST" {
            if payload + 4 > data.len() {
                return CompatibilityLabEvidenceReport::rejected("AVI LIST 头不完整");
            }
            if &data[payload..payload + 4] == b"hdrl" {
                let inner_start = payload + 4;
                let inner_end =
                    usize::try_from(chunk_end.min(data.len() as u64)).unwrap_or(data.len());
                let mut inner = inner_start;
                let mut inner_chunks = 0;
                while inner + 8 <= inner_end && inner_chunks < 128 {
                    inner_chunks += 1;
                    let Some(inner_size) = read_u32_le(&data, inner + 4).map(u64::from) else {
                        break;
                    };
                    let inner_payload = inner + 8;
                    let inner_chunk_end = (inner_payload as u64).saturating_add(inner_size);
                    if inner_chunk_end > data.len() as u64 {
                        break;
                    }
                    if &data[inner..inner + 4] == b"avih" && inner_size >= 40 {
                        width = read_u32_le(&data, inner_payload + 32).filter(|value| *value > 0);
                        height = read_u32_le(&data, inner_payload + 36).filter(|value| *value > 0);
                    }
                    let advance = inner_size.saturating_add(inner_size & 1);
                    let Some(next) = (inner_payload as u64).checked_add(advance) else {
                        break;
                    };
                    let Ok(next) = usize::try_from(next) else {
                        break;
                    };
                    if next <= inner {
                        break;
                    }
                    inner = next;
                }
            } else if &data[payload..payload + 4] == b"movi" {
                found_movi = true;
                media_bytes = media_bytes.saturating_add(chunk_size.saturating_sub(4));
            }
        }
        let Some(next) = (payload as u64).checked_add(chunk_size.saturating_add(chunk_size & 1))
        else {
            break;
        };
        let Ok(next) = usize::try_from(next) else {
            break;
        };
        if next <= offset {
            break;
        }
        offset = next;
    }
    if !found_movi {
        return CompatibilityLabEvidenceReport::rejected("AVI 容器缺少 movi 媒体列表");
    }
    validated_report(
        CompatibilityLabEvidenceKind::Video,
        extension,
        length,
        VIDEO_EXTENSIONS,
        width,
        height,
        media_bytes,
    )
}

fn ebml_vint_length(first_byte: u8) -> Option<usize> {
    if first_byte == 0 {
        return None;
    }
    let mut mask = 0x80_u8;
    for length in 1..=8 {
        if first_byte & mask != 0 {
            return Some(length);
        }
        mask >>= 1;
    }
    None
}

fn ebml_read_id(data: &[u8], offset: usize) -> Option<(u64, usize)> {
    let first = *data.get(offset)?;
    let length = ebml_vint_length(first)?;
    let bytes = data.get(offset..offset.checked_add(length)?)?;
    let mut value = 0_u64;
    for byte in bytes {
        value = (value << 8) | u64::from(*byte);
    }
    Some((value, offset + length))
}

fn ebml_read_size(data: &[u8], offset: usize) -> Option<(Option<u64>, usize)> {
    let first = *data.get(offset)?;
    let length = ebml_vint_length(first)?;
    let bytes = data.get(offset..offset.checked_add(length)?)?;
    let mut value = u64::from(first & (0xFF >> length));
    for byte in &bytes[1..] {
        value = (value << 8) | u64::from(*byte);
    }
    let unknown_marker = (1_u64 << (7 * length)) - 1;
    let size = if value == unknown_marker {
        None
    } else {
        Some(value)
    };
    Some((size, offset + length))
}

fn ebml_doc_type(data: &[u8]) -> Option<String> {
    let mut offset = 0_usize;
    for _ in 0..16 {
        if offset >= data.len() {
            return None;
        }
        let (id, after_id) = ebml_read_id(data, offset)?;
        let (size, after_size) = ebml_read_size(data, after_id)?;
        let size = size?;
        let payload_start = after_size;
        let payload_end = payload_start.checked_add(usize::try_from(size).ok()?)?;
        if payload_end > data.len() {
            return None;
        }
        if id == 0x1A45_DFA3 {
            let mut inner = payload_start;
            for _ in 0..64 {
                if inner >= payload_end {
                    return None;
                }
                let (child_id, after_child_id) = ebml_read_id(data, inner)?;
                let (child_size, after_child_size) = ebml_read_size(data, after_child_id)?;
                let child_size = child_size?;
                let child_end = after_child_size.checked_add(usize::try_from(child_size).ok()?)?;
                if child_end > payload_end {
                    return None;
                }
                if child_id == 0x4282 {
                    return Some(
                        ascii(data, after_child_size, child_size as usize)
                            .trim()
                            .to_owned(),
                    );
                }
                inner = child_end;
            }
            return None;
        }
        offset = payload_end;
    }
    None
}

#[derive(Default)]
struct EbmlScan {
    width: Option<u32>,
    height: Option<u32>,
    media_bytes: u64,
}

fn ebml_unsigned(data: &[u8], start: usize, end: usize) -> Option<u64> {
    let bytes = data.get(start..end)?;
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    let mut value = 0_u64;
    for byte in bytes {
        value = (value << 8) | u64::from(*byte);
    }
    Some(value)
}

fn ebml_video_dims(data: &[u8], start: usize, end: usize) -> Option<(u32, u32)> {
    let mut offset = start;
    let mut width = None;
    let mut height = None;
    for _ in 0..64 {
        if offset + 1 >= end || offset >= data.len() {
            break;
        }
        let (id, after_id) = ebml_read_id(data, offset)?;
        let (size, after_size) = ebml_read_size(data, after_id)?;
        let size = size?;
        let payload_end = after_size.checked_add(usize::try_from(size).ok()?)?;
        if payload_end > end || payload_end > data.len() {
            return None;
        }
        if id == 0xB0 {
            width = ebml_unsigned(data, after_size, payload_end)
                .and_then(|value| u32::try_from(value).ok());
        } else if id == 0xBA {
            height = ebml_unsigned(data, after_size, payload_end)
                .and_then(|value| u32::try_from(value).ok());
        }
        if let (Some(width), Some(height)) = (width, height) {
            return Some((width, height));
        }
        offset = payload_end;
    }
    None
}

fn ebml_scan(data: &[u8], start: usize, end: usize, depth: usize, scan: &mut EbmlScan) {
    if depth > 6 {
        return;
    }
    let mut offset = start;
    for _ in 0..512 {
        if offset + 1 >= end || offset >= data.len() {
            return;
        }
        let Some((id, after_id)) = ebml_read_id(data, offset) else {
            return;
        };
        let Some((size, after_size)) = ebml_read_size(data, after_id) else {
            return;
        };
        let payload_start = after_size;
        if payload_start > end {
            return;
        }
        let unknown = size.is_none();
        let payload_end = match size {
            Some(size) => match usize::try_from(size)
                .ok()
                .and_then(|size| payload_start.checked_add(size))
            {
                Some(value) => value.min(end).min(data.len()),
                None => return,
            },
            None => end.min(data.len()),
        };
        if payload_end < payload_start {
            return;
        }
        if id == 0x1F43_B675 {
            scan.media_bytes = scan
                .media_bytes
                .saturating_add((payload_end - payload_start) as u64);
            if unknown {
                return;
            }
            offset = payload_end;
            continue;
        }
        if id == 0xE0 {
            if let Some((width, height)) = ebml_video_dims(data, payload_start, payload_end) {
                scan.width = Some(width);
                scan.height = Some(height);
            }
        } else if matches!(id, 0x1853_8067 | 0x1549_A966 | 0x1654_AE6B | 0xAE | 0xE0) {
            ebml_scan(data, payload_start, payload_end, depth + 1, scan);
        }
        if unknown {
            return;
        }
        if payload_end <= offset {
            return;
        }
        offset = payload_end;
    }
}

fn ebml_report(file: &mut File, length: u64, extension: &str) -> CompatibilityLabEvidenceReport {
    let read_length = length.min(MAXIMUM_HEADER_READ as u64) as usize;
    let Some(data) = read_slice_at(file, 0, read_length, length) else {
        return CompatibilityLabEvidenceReport::rejected("Matroska/WebM 文件头无法读取");
    };
    let doc_type = ebml_doc_type(&data);
    if !matches!(doc_type.as_deref(), Some("webm") | Some("matroska")) {
        return CompatibilityLabEvidenceReport::rejected("Matroska/WebM 文件头不合法");
    }
    let mut scan = EbmlScan::default();
    ebml_scan(&data, 0, data.len(), 0, &mut scan);
    validated_report(
        CompatibilityLabEvidenceKind::Video,
        extension,
        length,
        VIDEO_EXTENSIONS,
        scan.width,
        scan.height,
        scan.media_bytes,
    )
}

fn validated_report(
    kind: CompatibilityLabEvidenceKind,
    extension: &str,
    length: u64,
    extensions: &[&str],
    width: Option<u32>,
    height: Option<u32>,
    media_bytes: u64,
) -> CompatibilityLabEvidenceReport {
    if !extensions.contains(&extension) {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "文件扩展名 .{} 与内容（{}）不符",
            if extension.is_empty() {
                "(无)"
            } else {
                extension
            },
            kind.as_str()
        ));
    }
    if length < MINIMUM_IMAGE_BYTES {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "{} 证据文件过小：{length} 字节，至少需要 {MINIMUM_IMAGE_BYTES} 字节",
            kind.as_str()
        ));
    }
    if matches!(
        kind,
        CompatibilityLabEvidenceKind::Image | CompatibilityLabEvidenceKind::Video
    ) {
        let (Some(width), Some(height)) = (width, height) else {
            return CompatibilityLabEvidenceReport::rejected(format!(
                "画面尺寸不足：未知×未知，至少需要 {MINIMUM_CAPTURE_WIDTH}×{MINIMUM_CAPTURE_HEIGHT}"
            ));
        };
        if width < MINIMUM_CAPTURE_WIDTH || height < MINIMUM_CAPTURE_HEIGHT {
            return CompatibilityLabEvidenceReport::rejected(format!(
                "画面尺寸不足：{width}×{height}，至少需要 {MINIMUM_CAPTURE_WIDTH}×{MINIMUM_CAPTURE_HEIGHT}"
            ));
        }
    }
    if kind == CompatibilityLabEvidenceKind::Video && media_bytes < MINIMUM_VIDEO_MEDIA_BYTES {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "视频容器没有实际媒体数据：{media_bytes} 字节，至少需要 {MINIMUM_VIDEO_MEDIA_BYTES} 字节"
        ));
    }
    if kind == CompatibilityLabEvidenceKind::Audio && length < MINIMUM_AUDIO_BYTES {
        return CompatibilityLabEvidenceReport::rejected(format!(
            "音频证据文件过小：{length} 字节，至少需要 {MINIMUM_AUDIO_BYTES} 字节"
        ));
    }
    CompatibilityLabEvidenceReport::validated(kind, width, height, length)
}
