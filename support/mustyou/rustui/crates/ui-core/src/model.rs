use serde::{Deserialize, Serialize};

pub type Key = String;

/// Align a logical coordinate to the nearest rendered pixel edge.
pub fn snap_to_device_pixel(value: f64, device_pixel_ratio: f64) -> f64 {
    if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 {
        (value * device_pixel_ratio).round() / device_pixel_ratio
    } else {
        value
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct NodeId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Bounds {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        self.x <= x && x < self.right() && self.y <= y && y < self.bottom()
    }

    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        // A fully visible control must retain its measured extent even when
        // its left or top edge falls between physical pixels.
        let end = |start: f32, extent: f32| f64::from(start) + f64::from(extent);
        let right = end(self.x, self.width).min(end(other.x, other.width));
        let bottom = end(self.y, self.height).min(end(other.y, other.height));
        Self::new(
            x,
            y,
            (right - f64::from(x)).max(0.0) as f32,
            (bottom - f64::from(y)).max(0.0) as f32,
        )
    }

    pub fn visible(self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self::new(
            mix(self.x, other.x),
            mix(self.y, other.y),
            mix(self.width, other.width),
            mix(self.height, other.height),
        )
    }
}

/// Position relative to the containing layout, outside the normal flow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AbsolutePosition {
    pub left: f32,
    pub top: f32,
}

/// A visual translation applied to a node and its descendants after layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Translation {
    pub x: f32,
    pub y: f32,
}

/// Rotation in radians around a pivot expressed in the node's local pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rotation {
    pub radians: f64,
    pub pivot_x: f32,
    pub pivot_y: f32,
}

/// Visual scaling around a pivot in the node's local coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scale {
    pub x: f32,
    pub y: f32,
    pub pivot_x: f32,
    pub pivot_y: f32,
}

impl Scale {
    pub fn is_identity(self) -> bool {
        self.x == 1.0 && self.y == 1.0
    }
}

/// How a rounded or attached shape clips its contents. Omit the shape to
/// leave the contents unclipped. This setting does not change hit testing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeClipBehavior {
    HardEdge,
    #[default]
    AntiAlias,
    AntiAliasWithSaveLayer,
}

impl ShapeClipBehavior {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::AntiAlias
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CornerRadii {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl CornerRadii {
    /// Scale all corners together when adjacent radii exceed the bounds.
    pub fn normalized(self, width: f32, height: f32) -> Self {
        let factor = [
            (width, self.top_left + self.top_right),
            (width, self.bottom_left + self.bottom_right),
            (height, self.top_left + self.bottom_left),
            (height, self.top_right + self.bottom_right),
        ]
        .into_iter()
        .fold(1.0_f32, |factor, (extent, sum)| {
            if sum > 0.0 {
                factor.min(extent.max(0.0) / sum)
            } else {
                factor
            }
        });
        Self {
            top_left: self.top_left * factor,
            top_right: self.top_right * factor,
            bottom_right: self.bottom_right * factor,
            bottom_left: self.bottom_left * factor,
        }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            top_left: mix(self.top_left, other.top_left),
            top_right: mix(self.top_right, other.top_right),
            bottom_right: mix(self.bottom_right, other.bottom_right),
            bottom_left: mix(self.bottom_left, other.bottom_left),
        }
    }

    pub fn contains(self, bounds: Bounds, x: f32, y: f32) -> bool {
        if !bounds.contains(x, y) {
            return false;
        }
        let r = self.normalized(bounds.width, bounds.height);
        let corners = [
            (
                bounds.x + r.top_left,
                bounds.y + r.top_left,
                r.top_left,
                x < bounds.x + r.top_left && y < bounds.y + r.top_left,
            ),
            (
                bounds.right() - r.top_right,
                bounds.y + r.top_right,
                r.top_right,
                x > bounds.right() - r.top_right && y < bounds.y + r.top_right,
            ),
            (
                bounds.right() - r.bottom_right,
                bounds.bottom() - r.bottom_right,
                r.bottom_right,
                x > bounds.right() - r.bottom_right && y > bounds.bottom() - r.bottom_right,
            ),
            (
                bounds.x + r.bottom_left,
                bounds.bottom() - r.bottom_left,
                r.bottom_left,
                x < bounds.x + r.bottom_left && y > bounds.bottom() - r.bottom_left,
            ),
        ];
        corners.into_iter().all(|(cx, cy, radius, in_corner)| {
            !in_corner || (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Column,
    Row,
    Grid,
    /// Flow items into another row when the available width is exhausted.
    Wrap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorRole {
    #[default]
    OnSurface,
    OnSurfaceVariant,
    SurfaceDim,
    SurfaceBright,
    SurfaceVariant,
    SurfaceTint,
    InverseSurface,
    InverseOnSurface,
    Background,
    OnBackground,
    Primary,
    OnPrimary,
    PrimaryContainer,
    OnPrimaryContainer,
    InversePrimary,
    PrimaryFixed,
    PrimaryFixedDim,
    OnPrimaryFixed,
    OnPrimaryFixedVariant,
    Secondary,
    OnSecondary,
    SecondaryContainer,
    OnSecondaryContainer,
    SecondaryFixed,
    SecondaryFixedDim,
    OnSecondaryFixed,
    OnSecondaryFixedVariant,
    Tertiary,
    OnTertiary,
    TertiaryContainer,
    OnTertiaryContainer,
    TertiaryFixed,
    TertiaryFixedDim,
    OnTertiaryFixed,
    OnTertiaryFixedVariant,
    Outline,
    OutlineVariant,
    Surface,
    SurfaceContainer,
    SurfaceContainerLow,
    SurfaceContainerHigh,
    SurfaceContainerHighest,
    SurfaceContainerLowest,
    Scrim,
    Shadow,
    Ink,
    /// Material icon ink without an explicit foreground override.
    DefaultIcon,
    Disabled,
    Error,
    OnError,
    ErrorContainer,
    OnErrorContainer,
    /// Application semantic extension for completed or healthy state.
    Success,
    OnSuccess,
    SuccessContainer,
    OnSuccessContainer,
    /// Application semantic extension for caution or recoverable risk.
    Warning,
    OnWarning,
    WarningContainer,
    OnWarningContainer,
    /// Application semantic extension for neutral informational status.
    Info,
    OnInfo,
    InfoContainer,
    OnInfoContainer,
    /// Opaque desktop selection surface shared by navigation and quick actions.
    NavigationSelection,
    MobileNavigationSelection,
}

/// Visual states shared by retained and directly painted split handles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitHandleStyle {
    #[default]
    Standard,
    Navigation,
}

impl SplitHandleStyle {
    pub(crate) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    pub fn bar_size(self, hovered: bool, grabbed: bool) -> (f64, f64) {
        match self {
            Self::Standard => {
                if grabbed {
                    (12.0, 64.0)
                } else if hovered {
                    (8.0, 62.0)
                } else {
                    (4.0, 60.0)
                }
            }
            Self::Navigation => {
                if grabbed {
                    (14.0, 72.0)
                } else if hovered {
                    (10.0, 64.0)
                } else {
                    (4.0, 56.0)
                }
            }
        }
    }
}

/// One Gaussian layer behind a surface. Dimensions use logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxShadow {
    pub offset: Translation,
    pub spread: f32,
    pub sigma: f32,
    pub rgba: [u8; 4],
}

/// A surface's physical path shadow, kept separate from its own clipping.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicalShadow {
    pub elevation: f32,
    pub color: ColorRole,
    pub alpha: f32,
    pub transparent_occluder: bool,
}

/// Shape of a surface joined to an anchor above its body. The caller
/// reserves horizontal space outside the body for the painted connections.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachedSurface {
    pub connection_radius: f64,
    pub bottom_radius: f64,
    pub connect_left: bool,
    pub connect_right: bool,
}

impl AttachedSurface {
    pub(crate) fn contains_body(self, bounds: Bounds, x: f32, y: f32) -> bool {
        let radius = self
            .bottom_radius
            .min(f64::from(bounds.width.min(bounds.height)) / 2.0) as f32;
        CornerRadii {
            bottom_left: radius,
            bottom_right: radius,
            ..CornerRadii::default()
        }
        .contains(bounds, x, y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceBorder {
    pub color: ColorRole,
    pub width: f32,
    pub alpha: f32,
}

/// A surface with a rotating sweep. The arc is expressed in turns.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceSweep {
    pub rotation: f64,
    pub arc: f32,
}

/// Tint to blend into a surface before it is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceTint {
    /// Use the theme's surface tint when no explicit color is supplied.
    pub color: Option<[u8; 4]>,
    pub opacity: u8,
}

/// Optional visual state layer for an otherwise transparent `HitTarget`.
/// Bounds, when present, are relative to the target's layout rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitTargetStyle {
    #[serde(default, skip_serializing_if = "is_false")]
    pub autofocus: bool,
    pub hover_color: ColorRole,
    pub focus_color: ColorRole,
    pub pressed_color: ColorRole,
    pub hover_opacity: f32,
    pub focus_opacity: f32,
    pub pressed_opacity: f32,
    pub radius: f32,
    pub bounds: Option<Bounds>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub composite_focus: bool,
    /// Draw one rounded ink surface, without the custom-border clip.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rounded_ink: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppress_focus_outline: bool,
    /// Paint focus feedback after traversal, not after a pointer selection.
    #[serde(default, skip_serializing_if = "is_false")]
    pub keyboard_focus_only: bool,
    /// Accept pointer events without requesting focus on press or traversal.
    #[serde(default, skip_serializing_if = "is_false")]
    pub exclude_focus: bool,
    /// A radio group can focus a member with arrows while skipping it on Tab.
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip_traversal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_ripple: Option<InkRippleFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_sparkle: Option<InkSparkleFrame>,
    /// Theme role and 8-bit opacity for the splash and its pressed highlight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_overlay: Option<(ColorRole, u8)>,
    /// Overrides the instantaneous pressed overlay with a Material ink highlight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_press_progress: Option<f32>,
}

/// Current painted frame of a contained ripple in target-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkRippleFrame {
    pub center: [f64; 2],
    pub radius: f64,
    pub opacity: f64,
}

/// Current frame of a contained Material InkSparkle in target-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkSparkleFrame {
    pub center: [f32; 2],
    pub radius_scale: f32,
    pub max_radius: f32,
    pub alpha: f32,
    pub sparkle_alpha: f32,
    pub turbulence_seed: f32,
}

impl HitTargetStyle {
    pub const fn new(color: ColorRole, radius: f32, hover: f32, focus: f32, pressed: f32) -> Self {
        Self {
            autofocus: false,
            hover_color: color,
            focus_color: color,
            pressed_color: color,
            hover_opacity: hover,
            focus_opacity: focus,
            pressed_opacity: pressed,
            radius,
            bounds: None,
            composite_focus: false,
            rounded_ink: false,
            suppress_focus_outline: false,
            keyboard_focus_only: false,
            exclude_focus: false,
            skip_traversal: false,
            ink_ripple: None,
            ink_sparkle: None,
            ink_overlay: None,
            ink_press_progress: None,
        }
    }
    pub const fn with_ink_overlay(mut self, role: ColorRole, alpha: u8) -> Self {
        self.ink_overlay = Some((role, alpha));
        self
    }

    /// Preserve the focus layer when a hover or press layer is also present.
    pub const fn with_composited_focus(mut self) -> Self {
        self.composite_focus = true;
        self
    }
    pub const fn with_rounded_ink(mut self) -> Self {
        self.rounded_ink = true;
        self
    }
    pub const fn with_keyboard_focus_only(mut self) -> Self {
        self.keyboard_focus_only = true;
        self
    }

    /// Uses the focus ink alone when the reference control has no outline.
    pub const fn with_ink_only_focus(mut self) -> Self {
        self.suppress_focus_outline = true;
        self
    }
    pub const fn with_bounds(mut self, bounds: Bounds) -> Self {
        self.bounds = Some(bounds);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u16)]
pub enum MaterialIcon {
    HourglassEmptyRounded,
    TravelExploreRounded,
    DownloadRounded,
    PauseCircleOutlineRounded,
    FactCheckOutlined,
    CheckCircleOutlineRounded,
    ErrorOutlineRounded,
    BlockRounded,
    WarningAmberRounded,
    CropSquareRounded,
    WidthNormalRounded,
    HorizontalRuleRounded,
    InterestsRounded,
    ViewSidebarRounded,
    AnchorRounded,
    ViewAgendaRounded,
    SwipeRounded,
    VisibilityOffRounded,
    LayersRounded,
    ViewTimelineRounded,
    WidgetsOutlined,
    WidgetsRounded,
    WebAssetOutlined,
    WebAssetRounded,
    AnimationOutlined,
    AnimationRounded,
    ExtensionOutlined,
    ExtensionRounded,
    RuleFolderOutlined,
    RuleFolderRounded,
    SearchRounded,
    FirstPageRounded,
    ChevronLeftRounded,
    ChevronRightRounded,
    LastPageRounded,
    ChecklistRounded,
    SelectAllRounded,
    DeselectRounded,
    ArrowForwardRounded,
    ArrowDropDown,
    Check,
    TabRounded,
    OpenInNewRounded,
    CloseRounded,
    AddRounded,
    FolderOpenRounded,
    ArrowUpwardRounded,
    RefreshRounded,
    StorageRounded,
    FolderOutlined,
    LockOutlineRounded,
    FolderRounded,
    CheckCircleRounded,
    ImageOutlined,
    MovieOutlined,
    AudioFileOutlined,
    ArchiveOutlined,
    DescriptionOutlined,
    InsertDriveFileOutlined,
    ArrowBackRounded,
    ContentCopyRounded,
    ShareOutlined,
    IosShareRounded,
    AndroidRounded,
    PlayCircleOutlineRounded,
    CancelOutlined,
    DeleteSweepOutlined,
    DeleteForeverOutlined,
    VerifiedOutlined,
    SaveOutlined,
    RestartAltRounded,
    AddCircleOutlineRounded,
    AppsRounded,
    ArticleOutlined,
    AutoAwesomeMotionRounded,
    AutoAwesomeRounded,
    AutoAwesomeOutlined,
    DevicesOutlined,
    ReplayRounded,
    CheckRounded,
    AutoStoriesOutlined,
    BlurOnRounded,
    BoltRounded,
    BugReportOutlined,
    BuildCircleOutlined,
    ChatBubbleOutlineRounded,
    CheckBoxRounded,
    ListAltRounded,
    CheckBoxOutlined,
    CodeRounded,
    Crop169Rounded,
    DownloadOutlined,
    EditNoteRounded,
    FavoriteOutlineRounded,
    FilterAltOutlined,
    ForumOutlined,
    GridViewRounded,
    Inventory2Outlined,
    LanguageRounded,
    LayersOutlined,
    LibraryMusicOutlined,
    MenuOpenRounded,
    NavigationRounded,
    NotificationsActiveOutlined,
    OndemandVideoRounded,
    PaletteOutlined,
    Colorize,
    PhotoLibraryOutlined,
    PieChartOutlineRounded,
    PinchRounded,
    RadioButtonChecked,
    RadioButtonCheckedRounded,
    ReportProblemOutlined,
    RocketLaunchOutlined,
    SensorsRounded,
    SettingsOutlined,
    SmartButtonRounded,
    SpeedRounded,
    StraightenRounded,
    SwapHorizRounded,
    SwipeRightAltRounded,
    TextFieldsRounded,
    TitleRounded,
    ToggleOnOutlined,
    TuneRounded,
    UnfoldMoreRounded,
    VerticalAlignBottomRounded,
    VerticalSplitRounded,
    ViewDayOutlined,
    ViewListOutlined,
    ViewQuiltOutlined,
    ViewSidebarOutlined,
    ViewWeekOutlined,
    WaterDropOutlined,
    WavesRounded,
    WorkspacesOutline,
    CreateNewFolderOutlined,
    PlayArrowRounded,
    HomeOutlined,
    HomeRounded,
    SettingsRounded,
    FileDownloadOutlined,
    CheckCircleOutline,
    InfoOutlineRounded,
    AccessibilityNewRounded,
    ArrowBack,
    Search,
    ArrowDropDownRounded,
    DriveFileRenameOutline,
    PushPinOutlined,
    ArrowBackIosNew,
    ArrowForwardIos,
    Autorenew,
    Brightness6Outlined,
    ChevronRight,
    Circle,
    Close,
    CloseFullscreen,
    CopyOutlined,
    ErrorOutline,
    Fullscreen,
    FullscreenExit,
    Home,
    MonitorHeart,
    Opacity,
    OpenInNew,
    PlaylistPlayRounded,
    QueryStatsOutlined,
    Refresh,
    ScreenshotMonitor,
    SettingsBackupRestore,
    Speed,
    SportsEsports,
    StopCircle,
    TouchApp,
    Translate,
    ViewAgendaOutlined,
    ViewList,
    VolumeOffOutlined,
    VolumeUpOutlined,
    AccountTreeOutlined,
    Add,
    AddCircleOutline,
    AirlineSeatReclineNormalOutlined,
    Android,
    AppsOutlined,
    ArrowDownward,
    ArrowForward,
    ArrowUpward,
    AspectRatioOutlined,
    AutoAwesome,
    AvTimerOutlined,
    BackpackOutlined,
    BackupOutlined,
    BadgeOutlined,
    BlockOutlined,
    BlurCircular,
    BlurOnOutlined,
    BoltOutlined,
    BookmarksOutlined,
    BrightnessAutoRounded,
    BrokenImageOutlined,
    BusinessOutlined,
    CameraAlt,
    CasinoOutlined,
    CenterFocusStrongOutlined,
    CheckCircle,
    CircleOutlined,
    CleaningServicesOutlined,
    Clear,
    CloudDownloadOutlined,
    CloudDownloadRounded,
    CloudOff,
    CloudOutlined,
    Code,
    CodeOutlined,
    CollectionsBookmarkOutlined,
    ColorLensOutlined,
    ComputerOutlined,
    ControlCameraOutlined,
    DashboardCustomizeOutlined,
    DataObject,
    DataObjectOutlined,
    DeleteOutline,
    DensityMedium,
    DesktopWindows,
    DesktopWindowsOutlined,
    DeveloperBoard,
    DeveloperBoardOutlined,
    DeveloperModeOutlined,
    DirectionsRun,
    DirectionsRunOutlined,
    DisplaySettings,
    DnsOutlined,
    DockOutlined,
    Download,
    DownloadDone,
    Downloading,
    DownloadingOutlined,
    DragIndicator,
    DriveFileMoveOutline,
    EditOutlined,
    Error,
    EventOutlined,
    ExitToApp,
    ExpandLess,
    ExpandMore,
    Fingerprint,
    FitScreen,
    FolderOffOutlined,
    FolderOpen,
    FolderOpenOutlined,
    FolderZipOutlined,
    Gamepad,
    GamepadOutlined,
    GavelOutlined,
    GestureOutlined,
    HdrOnOutlined,
    HealthAndSafetyOutlined,
    HideImageOutlined,
    History,
    HourglassEmpty,
    HourglassTopRounded,
    HubOutlined,
    ImageNotSupportedOutlined,
    ImageSearch,
    ImageSearchOutlined,
    InfoOutline,
    Inventory2,
    Inventory2Rounded,
    IosShareOutlined,
    JoinInner,
    KeyOffOutlined,
    KeyOutlined,
    KeyboardArrowDown,
    KeyboardArrowUp,
    KeyboardOutlined,
    LanguageOutlined,
    Layers,
    LibraryAddOutlined,
    Link,
    LocalFireDepartmentOutlined,
    LockOutline,
    Logout,
    ManageSearch,
    ManageSearchOutlined,
    MapOutlined,
    Memory,
    MemoryOutlined,
    MenuBookOutlined,
    MenuOpen,
    MonitorHeartOutlined,
    MoreVert,
    MotionPhotosOffOutlined,
    MouseOutlined,
    NetworkCheckOutlined,
    Notes,
    OpacityOutlined,
    OpenInBrowser,
    OpenInFullOutlined,
    OpenInNewOutlined,
    Pause,
    PeopleOutline,
    PhoneAndroid,
    PhotoLibrary,
    PlayArrow,
    PlayArrowOutlined,
    PlayCircle,
    PlayCircleOutline,
    PlaylistRemove,
    PolicyOutlined,
    PsychologyOutlined,
    Public,
    PublicOffOutlined,
    RadioButtonOff,
    RadioButtonUnchecked,
    Redo,
    RemoveCircleOutline,
    RestartAlt,
    RestoreOutlined,
    RuleOutlined,
    Schedule,
    ScheduleOutlined,
    ScienceOutlined,
    ScreenRotationAlt,
    ScreenRotationAltOutlined,
    SdStorageOutlined,
    SearchOff,
    SearchOffOutlined,
    SecurityOutlined,
    SellOutlined,
    SettingsBackupRestoreOutlined,
    SlowMotionVideo,
    SourceOutlined,
    SpeedOutlined,
    SportsEsportsOutlined,
    SportsMartialArtsOutlined,
    Star,
    StarOutline,
    Stop,
    StorageOutlined,
    SwipeOutlined,
    Sync,
    SyncAlt,
    SystemUpdateAlt,
    Terminal,
    TerminalOutlined,
    TimerOffOutlined,
    TimerOutlined,
    TouchAppOutlined,
    TranslateOutlined,
    TravelExplore,
    Tune,
    TuneOutlined,
    TvOutlined,
    UnarchiveOutlined,
    Undo,
    UploadFile,
    UploadFileOutlined,
    VerifiedUserOutlined,
    VerticalAlignTop,
    VideoFileOutlined,
    VideoLibraryOutlined,
    VideogameAsset,
    ViewCarouselOutlined,
    ViewInArOutlined,
    Visibility,
    VisibilityOff,
    VisibilityOffOutlined,
    VisibilityOutlined,
    WarningAmberOutlined,
    WifiTethering,
    WindowOutlined,
    WineBarOutlined,
    ZoomOutMap,
    ZoomOutMapOutlined,
    Menu,
    Sort,
    ContentCut,
    ContentCopy,
    ContentPaste,
    CheckBox,
    CheckBoxOutlineBlank,
    FolderSharedOutlined,
    Smartphone,
    TabletAndroid,
    MusicNoteOutlined,
    CameraAltOutlined,
    HelpOutline,
    AutoAwesomeMotion,
    AutoStories,
    Extension,
    GridView,
    KeyboardCommandKey,
    Map,
    MenuBook,
    TheaterComedy,
    ViewInAr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    pub direction: Direction,
    pub columns: u16,
    /// Explicit one-based (row, column) start in a parent grid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_cell: Option<(i16, i16)>,
    pub rtl: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub min_height: f32,
    pub max_width: Option<f32>,
    pub padding: f32,
    pub gap: f32,
    pub grow: f32,
    /// Stretch children across the cross axis instead of centering them in a row.
    #[serde(skip_serializing_if = "is_false")]
    pub stretch_children: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub absolute: Option<AbsolutePosition>,
    /// Align the positioned origin to this device pixel ratio after layout.
    /// This moves the subtree without rounding its measured size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_aligned_dpr: Option<f64>,
    /// Horizontal travel of a retained layer, already included in translation.
    /// Pixel-aligned descendants snap in the layer's unscrolled coordinates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixel_grid_offset_x: Option<f32>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            direction: Direction::Column,
            columns: 1,
            grid_cell: None,
            rtl: false,
            width: None,
            height: None,
            min_height: 0.0,
            max_width: None,
            padding: 0.0,
            gap: 0.0,
            grow: 0.0,
            stretch_children: false,
            absolute: None,
            pixel_aligned_dpr: None,
            pixel_grid_offset_x: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Group,
    TabList,
    Tab,
    Dialog,
    Heading,
    Text,
    Button,
    Switch,
    CheckBox,
    Radio,
    TextInput,
    Slider,
    Progress,
    ScrollView,
    Separator,
    ContentInfo,
    Region,
    Link,
    Image,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonStyle {
    #[default]
    Filled,
    Tonal,
    Outlined,
    Text,
    Elevated,
}

/// Retained drawing and input metrics for a FlutterDesign pill slider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SliderVisual {
    pub track_height: f64,
    pub outline_width: f64,
    pub unit: f32,
    pub font_size: f32,
    pub tracking: f32,
    pub continuous_step: f32,
    pub divisions: Option<u32>,
    pub display: String,
}

/// Logical position of a button inside a uniform segmented control.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SegmentVisual {
    pub index: usize,
    pub count: usize,
    pub previous_disabled: bool,
}

/// Painted button dimensions in logical units, independent of its hit bounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonVisual {
    /// Offset of the icon and label toward the logical start edge.
    #[serde(default)]
    pub leading_bias: f32,
    pub size: Size,
    pub label_size: f32,
    pub outline_width: f32,
    pub device_pixel_ratio: f64,
}

/// Named geometry from Material UI 1.14.0, in MaterialShapes.all order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialShape {
    Circle,
    Square,
    Slanted,
    Arch,
    SemiCircle,
    Oval,
    Pill,
    Triangle,
    Arrow,
    Fan,
    Diamond,
    ClamShell,
    Pentagon,
    Gem,
    Sunny,
    VerySunny,
    Cookie4Sided,
    Cookie6Sided,
    Cookie7Sided,
    Cookie9Sided,
    Cookie12Sided,
    Clover4Leaf,
    Clover8Leaf,
    Burst,
    SoftBurst,
    Boom,
    SoftBoom,
    Flower,
    Puffy,
    PuffyDiamond,
    Ghostish,
    PixelCircle,
    PixelTriangle,
    Bun,
    Heart,
}

impl MaterialShape {
    pub const ALL: [Self; 35] = [
        Self::Circle,
        Self::Square,
        Self::Slanted,
        Self::Arch,
        Self::SemiCircle,
        Self::Oval,
        Self::Pill,
        Self::Triangle,
        Self::Arrow,
        Self::Fan,
        Self::Diamond,
        Self::ClamShell,
        Self::Pentagon,
        Self::Gem,
        Self::Sunny,
        Self::VerySunny,
        Self::Cookie4Sided,
        Self::Cookie6Sided,
        Self::Cookie7Sided,
        Self::Cookie9Sided,
        Self::Cookie12Sided,
        Self::Clover4Leaf,
        Self::Clover8Leaf,
        Self::Burst,
        Self::SoftBurst,
        Self::Boom,
        Self::SoftBoom,
        Self::Flower,
        Self::Puffy,
        Self::PuffyDiamond,
        Self::Ghostish,
        Self::PixelCircle,
        Self::PixelTriangle,
        Self::Bun,
        Self::Heart,
    ];
}

/// Painted vector symbols that do not use the Material Icons font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorIcon {
    RingSpinner,
    SidebarMenu,
    PopupWedge {
        side: u8,
    },
    PickerCalendar,
    PickerClock,
    PickerRange {
        rtl: bool,
    },
    PickerClear,
    /// Floating label notches use local input field coordinates.
    PickerOutline {
        stroke: u8,
        gap_start: u32,
        gap_end: u32,
    },
    CarouselChevron {
        right: bool,
        disabled: bool,
    },
    MaterialShape {
        shape: MaterialShape,
        squash_bits: u64,
    },
    /// Zero selects the determinate morph. One through seven form the loop.
    /// Phase and rotation retain the host's full precision across serialization.
    LoadingIndicator {
        morph: u8,
        progress_bits: u64,
        rotation_bits: u64,
    },
    AvatarSilhouette,
    DeviceShell {
        face: [u8; 3],
        edge: [u8; 3],
        radius: u8,
    },
    LaptopBase {
        face: [u8; 3],
        edge: [u8; 3],
        lip: u32,
    },
    DeviceStatus,
    AndroidNavigation,
    OpeningQuote,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Widget {
    Group,
    Dialog {
        title: String,
    },
    Surface {
        color: ColorRole,
        radius: f32,
    },
    Icon {
        icon: MaterialIcon,
        size: f32,
        color: ColorRole,
    },
    Text {
        text: String,
        size: f32,
        color: ColorRole,
        heading: bool,
    },
    Button {
        label: String,
        style: ButtonStyle,
    },
    /// A labeled interactive region that paints no visible control or text.
    HitTarget {
        label: String,
    },
    AppSwitch {
        label: String,
        checked: bool,
    },
    Checkbox {
        label: String,
        checked: bool,
    },
    Radio {
        label: String,
        selected: bool,
    },
    Input {
        label: String,
        value: String,
        hint: String,
        multiline: bool,
    },
    Slider {
        label: String,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
    },
    Progress {
        label: String,
        value: f32,
    },
    ProgressBar {
        label: String,
        value: Option<f32>,
        track: ColorRole,
        thickness: f32,
    },
    Scroll,
    Divider,
    /// Shared straight-alpha sRGB pixels. The layout box sets the painted extent.
    RasterImage {
        width: u16,
        height: u16,
        rgba: std::sync::Arc<[u8]>,
    },
    VectorIcon {
        icon: VectorIcon,
        alpha: u8,
        size: f32,
        color: ColorRole,
    },
}

impl Widget {
    pub fn role(&self) -> Role {
        match self {
            Self::Group | Self::Surface { .. } | Self::Icon { .. } | Self::VectorIcon { .. } => {
                Role::Group
            }
            Self::RasterImage { .. } => Role::Image,
            Self::Dialog { .. } => Role::Dialog,
            Self::Text { heading: true, .. } => Role::Heading,
            Self::Text { .. } => Role::Text,
            Self::Button { .. } | Self::HitTarget { .. } => Role::Button,
            Self::AppSwitch { .. } => Role::Switch,
            Self::Checkbox { .. } => Role::CheckBox,
            Self::Radio { .. } => Role::Radio,
            Self::Input { .. } => Role::TextInput,
            Self::Slider { .. } => Role::Slider,
            Self::Progress { .. } | Self::ProgressBar { .. } => Role::Progress,
            Self::Scroll => Role::ScrollView,
            Self::Divider => Role::Separator,
        }
    }

    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Text { text, .. } | Self::Dialog { title: text } => Some(text),
            Self::Button { label, .. }
            | Self::HitTarget { label }
            | Self::AppSwitch { label, .. }
            | Self::Checkbox { label, .. }
            | Self::Radio { label, .. }
            | Self::Input { label, .. }
            | Self::Slider { label, .. }
            | Self::Progress { label, .. }
            | Self::ProgressBar { label, .. } => Some(label),
            _ => None,
        }
    }

    pub fn interactive(&self) -> bool {
        matches!(
            self,
            Self::Button { .. }
                | Self::HitTarget { .. }
                | Self::AppSwitch { .. }
                | Self::Checkbox { .. }
                | Self::Radio { .. }
                | Self::Input { .. }
                | Self::Slider { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextOverflow {
    #[default]
    Wrap,
    /// A single line with an ellipsis when the available width is insufficient.
    Ellipsis,
    /// Fit the unwrapped line into its slot, centered vertically at the right
    /// edge. Never enlarge short text. Mirrors a right-aligned scaleDown box.
    ScaleDownRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextFormat {
    /// Overrides the widget's label size in logical units before theme scaling.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    pub weight: f32,
    pub letter_spacing: f32,
    /// The line height as a multiple of the effective font size.
    pub line_height: Option<f32>,
    pub overflow: TextOverflow,
    /// An explicit paragraph direction. Without one, detect direction from the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtl: Option<bool>,
    /// Use platform font metrics for even leading on supported single-line backends.
    /// Other backends retain their normal text rendering.
    #[serde(default, skip_serializing_if = "is_false")]
    pub platform_even_leading: bool,
    /// Explicit foreground role for disabled glyphs that do not use default fading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_foreground: Option<ColorRole>,
    /// Interpolates the text color toward another theme role.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_blend: Option<(ColorRole, f32)>,
    /// Blend the floating input label independently of the cursor and value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_label_blend: Option<(ColorRole, f32)>,
}

impl Default for TextFormat {
    fn default() -> Self {
        Self {
            font_size: None,
            weight: 400.0,
            letter_spacing: 0.0,
            line_height: None,
            overflow: TextOverflow::Wrap,
            rtl: None,
            platform_even_leading: false,
            color_blend: None,
            disabled_foreground: None,
            input_label_blend: None,
        }
    }
}

/// Logical placement of a controlled switch. Leading follows the text direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwitchLayout {
    pub leading: bool,
    pub touch: bool,
    pub autofocus: bool,
}

impl SwitchLayout {
    /// The track origin in local coordinates and the fit applied to its 52 × 32 drawing.
    pub fn track(self, bounds: Bounds, rtl: bool, row_scale: Option<f32>) -> (f64, f64, f64) {
        let width = f64::from(bounds.width);
        let height = f64::from(bounds.height);
        let Some(fit) = row_scale else {
            return ((width - 52.0) / 2.0, (height - 32.0) / 2.0, 1.0);
        };
        let (inset, scale) = if self.touch {
            (if self.leading { 20.0 } else { 28.0 }, 1.0)
        } else {
            let unit = f64::from(fit);
            (10.0 * unit, unit)
        };
        let left = if self.leading != rtl {
            inset
        } else {
            width - inset - 52.0 * scale
        };
        (left, (height - 32.0 * scale) / 2.0, scale)
    }

    pub fn hit(self, bounds: Bounds, rtl: bool, row_scale: Option<f32>, x: f32, y: f32) -> bool {
        if row_scale.is_none() {
            return bounds.contains(x, y);
        }
        let (left, top, scale) = self.track(bounds, rtl, row_scale);
        let (dx, dy) = if self.touch { (4.0, 8.0) } else { (0.0, 0.0) };
        Bounds::new(
            bounds.x + left as f32 - dx,
            bounds.y + top as f32 - dy,
            (52.0 * scale) as f32 + 2.0 * dx,
            (32.0 * scale) as f32 + 2.0 * dy,
        )
        .contains(x, y)
    }
}

/// A single-line draft kept out of drawing, accessibility and serialized views.
#[derive(Clone, PartialEq)]
pub struct ObscuredInput(String);

impl std::fmt::Debug for ObscuredInput {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("ObscuredInput")
    }
}

impl ObscuredInput {
    pub(crate) fn mask(text: &str) -> String {
        "•".repeat(text.chars().count())
    }

    pub(crate) fn replace(
        &self,
        mask: &str,
        range: std::ops::Range<usize>,
        inserted: &str,
    ) -> Option<String> {
        let boundary = |offset| {
            let scalars = mask.get(..offset)?.chars().count();
            Some(
                self.0
                    .char_indices()
                    .nth(scalars)
                    .map_or(self.0.len(), |(at, _)| at),
            )
        };
        let mut text = self.0.clone();
        text.replace_range(boundary(range.start)?..boundary(range.end)?, inserted);
        Some(text)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub key: Key,
    pub widget: Widget,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub children: Vec<View>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub input_excluded: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pointer_barrier: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pointer_clip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrollbar_owner: Option<Key>,
    /// Scroll keys retained while their page host is mounted. No child views are retained.
    #[serde(skip)]
    pub retained_scroll_keys: Option<Box<[Key]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_role: Option<Role>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_selected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_expanded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_target_style: Option<HitTargetStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_visual: Option<ButtonVisual>,
    /// Intrinsic horizontal inset per side for token-sized buttons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_inset: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_leading_icon: Option<MaterialIcon>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<SegmentVisual>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slider_visual: Option<Box<SliderVisual>>,
    /// Reserve a leading indeterminate indicator without altering the label.
    #[serde(default, skip_serializing_if = "is_false")]
    pub button_loading: bool,
    /// Opt-in pressed corner radius, interpolated from the resting clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_press_radius: Option<f32>,
    /// Scale of the 52×32 switch track in a full-width desktop settings row.
    #[serde(skip)]
    pub switch_track_scale: Option<f32>,
    #[serde(skip)]
    pub switch_layout: SwitchLayout,
    /// Animate hover using the button response or the 50 ms reference transition.
    #[serde(default, skip_serializing_if = "is_false")]
    pub animated_button_hover: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_format: Option<TextFormat>,
    /// Leading glyph drawn inside a filled input (`with_filled_input`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_prefix_icon: Option<MaterialIcon>,
    #[serde(skip)]
    pub input_secret: Option<Box<ObscuredInput>>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub semantics_excluded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_alpha: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_radii: Option<CornerRadii>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_fill_bounds: Option<Bounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_border: Option<SurfaceBorder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_color: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_srgba: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_sweep: Option<SurfaceSweep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_tint: Option<SurfaceTint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_shadow: Option<PhysicalShadow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_shadows: Option<Box<[crate::model::BoxShadow]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_surface: Option<AttachedSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_recording_offset: Option<Translation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<Translation>,
    /// Fractions of the measured width and height, added after layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fractional_translation: Option<Translation>,
    /// Paint, hit-test and semantic offset that leaves layout bounds untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_offset: Option<Translation>,
    /// Leave pointer coordinates in layout space for a paint-only slide.
    #[serde(default, skip_serializing_if = "is_false")]
    pub keep_hit_test_position: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Rotation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity_layer_bounds: Option<Bounds>,
    /// Gaussian sigma in logical pixels. Only this subtree is filtered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_blur_sigma: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_radii: Option<CornerRadii>,
    #[serde(default, skip_serializing_if = "ShapeClipBehavior::is_default")]
    pub shape_clip_behavior: ShapeClipBehavior,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hard_clip_rect: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub split_handle: bool,
    #[serde(default, skip_serializing_if = "SplitHandleStyle::is_standard")]
    pub split_handle_style: SplitHandleStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_handle_offset: Option<f32>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// 18 dp progress indicator and 8 dp gap.
pub const BUTTON_LOADING_WIDTH: f32 = 26.0;

impl View {
    #[track_caller]
    pub fn new(key: impl Into<Key>, widget: Widget) -> Self {
        let caller = std::panic::Location::caller();
        Self {
            key: key.into(),
            widget,
            layout: Layout::default(),
            children: Vec::new(),
            source: if cfg!(debug_assertions) {
                Some(Source {
                    file: caller.file().to_owned(),
                    line: caller.line(),
                    column: caller.column(),
                })
            } else {
                None
            },
            disabled: false,
            input_excluded: false,
            pointer_barrier: false,
            pointer_clip: false,
            scrollbar_owner: None,
            retained_scroll_keys: None,
            semantic_role: None,
            semantic_selected: None,
            semantic_expanded: None,
            semantic_value: None,
            hit_target_style: None,
            button_visual: None,
            button_inset: None,
            button_leading_icon: None,
            segment: None,
            slider_visual: None,
            button_loading: false,
            button_press_radius: None,
            switch_track_scale: None,
            switch_layout: SwitchLayout::default(),
            animated_button_hover: false,
            text_format: None,
            input_prefix_icon: None,
            input_secret: None,
            semantics_excluded: false,
            surface_alpha: None,
            surface_radii: None,
            surface_fill_bounds: None,
            surface_border: None,
            surface_color: None,
            surface_srgba: None,
            surface_sweep: None,
            surface_tint: None,
            physical_shadow: None,
            box_shadows: None,
            attached_surface: None,
            attached_recording_offset: None,
            translation: None,
            fractional_translation: None,
            visual_offset: None,
            keep_hit_test_position: false,
            rotation: None,
            scale: None,
            opacity: None,
            opacity_layer_bounds: None,
            image_blur_sigma: None,
            clip_radii: None,
            shape_clip_behavior: ShapeClipBehavior::default(),
            hard_clip_rect: false,
            split_handle: false,
            split_handle_style: SplitHandleStyle::Standard,
            split_handle_offset: None,
        }
    }

    #[track_caller]
    pub fn group(key: impl Into<Key>, children: impl IntoIterator<Item = Self>) -> Self {
        Self::new(key, Widget::Group).with_children(children)
    }

    #[track_caller]
    pub fn text(key: impl Into<Key>, text: impl Into<String>, size: f32) -> Self {
        Self::new(
            key,
            Widget::Text {
                text: text.into(),
                size,
                color: ColorRole::OnSurface,
                heading: false,
            },
        )
    }

    #[track_caller]
    pub fn button(key: impl Into<Key>, label: impl Into<String>, style: ButtonStyle) -> Self {
        Self::new(
            key,
            Widget::Button {
                label: label.into(),
                style,
            },
        )
    }

    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    pub fn with_children(mut self, children: impl IntoIterator<Item = Self>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    pub fn with_surface_alpha(mut self, alpha: f32) -> Self {
        self.surface_alpha = Some(alpha);
        self
    }

    pub fn with_surface_color(mut self, rgba: [u8; 4]) -> Self {
        self.surface_color = Some(rgba);
        self.surface_srgba = None;
        self
    }

    /// Use normalized, unpremultiplied sRGB for an animated surface fill.
    pub fn with_surface_srgba(mut self, rgba: [f32; 4]) -> Self {
        self.surface_color = None;
        self.surface_srgba = Some(rgba);
        self
    }

    /// Use a filled input field and a floating label. With no explicit radii
    /// the input retains its original decoration. The radius validator is
    /// shared with other surfaces, including for serialized views.
    pub fn with_filled_input(self, radii: CornerRadii) -> Self {
        self.with_surface_radii(radii)
    }

    /// Set the fill and shadow outline without clipping child views.
    pub fn with_surface_radii(mut self, radii: CornerRadii) -> Self {
        self.surface_radii = Some(radii);
        self
    }

    /// Record a decorative fill in this view's local canvas coordinates.
    /// Layout, child clipping and hit testing still use the view's bounds.
    pub fn with_surface_fill_bounds(mut self, bounds: Bounds) -> Self {
        self.surface_fill_bounds = Some(bounds);
        self
    }

    pub fn with_surface_sweep(mut self, rotation: f64, arc: f32) -> Self {
        self.surface_sweep = Some(SurfaceSweep { rotation, arc });
        self
    }

    pub fn with_surface_tint(mut self, tint: SurfaceTint) -> Self {
        self.surface_tint = Some(tint);
        self
    }

    pub fn with_box_shadows(mut self, layers: impl Into<Box<[BoxShadow]>>) -> Self {
        self.box_shadows = Some(layers.into());
        self
    }

    pub fn with_physical_shadow(mut self, shadow: PhysicalShadow) -> Self {
        self.physical_shadow = Some(shadow);
        self
    }

    /// Paint this surface and clip its children to its attached outline.
    pub fn with_attached_surface(mut self, shape: AttachedSurface) -> Self {
        self.attached_surface = Some(shape);
        self
    }

    /// Record the attached outline relative to an origin offset from this
    /// surface's layout origin. This does not change layout or hit testing.
    pub fn with_attached_recording_offset(mut self, x: f32, y: f32) -> Self {
        self.attached_recording_offset = Some(Translation { x, y });
        self
    }

    pub fn with_translation(mut self, x: f32, y: f32) -> Self {
        self.translation = Some(Translation { x, y });
        self
    }

    /// Offset painting, hit testing and semantics without moving layout bounds.
    pub fn with_visual_offset(mut self, x: f32, y: f32) -> Self {
        self.visual_offset = (x != 0.0 || y != 0.0).then_some(Translation { x, y });
        self
    }

    pub fn with_rotation(mut self, radians: impl Into<f64>, pivot_x: f32, pivot_y: f32) -> Self {
        self.rotation = Some(Rotation {
            radians: radians.into(),
            pivot_x,
            pivot_y,
        });
        self
    }

    /// Scale the node and its descendants after layout, before any rotation.
    pub fn with_scale(mut self, x: f32, y: f32, pivot_x: f32, pivot_y: f32) -> Self {
        self.scale = Some(Scale {
            x,
            y,
            pivot_x,
            pivot_y,
        });
        self
    }

    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    pub fn with_image_blur(mut self, sigma: f32) -> Self {
        self.image_blur_sigma = (sigma > 0.).then_some(sigma);
        self
    }

    /// Hint the opacity layer's paint bounds relative to this node's layout
    /// origin, before the node's own transform. This does not clip children.
    pub fn with_opacity_layer_bounds(mut self, bounds: Bounds) -> Self {
        self.opacity_layer_bounds = Some(bounds);
        self
    }

    pub fn with_semantic_selected(mut self, selected: bool) -> Self {
        self.semantic_selected = Some(selected);
        self
    }

    /// Group a set of mutually exclusive destinations. AccessKit's Windows
    /// provider needs a selection container for SelectionItem.GetSelectionContainer.
    pub fn with_navigation_group(mut self) -> Self {
        if cfg!(target_os = "windows") {
            self.semantic_role = Some(Role::TabList);
        }
        self
    }

    /// On Windows a selected Button exposes neither Invoke nor SelectionItem.
    /// A Tab keeps the selected state and routes Select to the same click action.
    /// Ordinary action buttons and other platforms retain their native roles.
    pub fn with_navigation_destination(self, selected: bool) -> Self {
        let target = self.with_semantic_selected(selected);
        if cfg!(target_os = "windows") {
            target.with_semantic_role(Role::Tab)
        } else {
            target
        }
    }

    /// Override the accessibility role without changing the widget's rendering or input.
    pub fn with_semantic_role(mut self, role: Role) -> Self {
        self.semantic_role = Some(role);
        self
    }

    /// Expose whether the control's associated content is expanded.
    pub fn with_semantic_expanded(mut self, expanded: bool) -> Self {
        self.semantic_expanded = Some(expanded);
        self
    }

    /// Readable text for a numeric range, in addition to its actual value.
    pub fn with_semantic_value(mut self, value: impl Into<String>) -> Self {
        self.semantic_value = Some(value.into());
        self
    }

    /// Opt in to a visual state layer; unstyled hit targets remain transparent.
    pub fn with_hit_target_style(mut self, style: HitTargetStyle) -> Self {
        self.hit_target_style = Some(style);
        self
    }

    pub fn with_button_visual(mut self, visual: ButtonVisual) -> Self {
        self.button_visual = Some(visual);
        self
    }

    /// Enable the pointer hover highlight transition on a button or switch.
    pub fn with_animated_button_hover(mut self) -> Self {
        self.animated_button_hover = true;
        self
    }

    pub fn with_text_format(mut self, format: TextFormat) -> Self {
        self.text_format = Some(format);
        self
    }

    /// Draw a 24dp leading icon inside a filled input. The input label, hint
    /// and value keep a 32dp start inset for the icon and its 8dp gap, as in
    /// FlutterDesign's dense desktop `InputDecoration`.
    pub fn with_input_prefix_icon(mut self, icon: MaterialIcon) -> Self {
        self.input_prefix_icon = Some(icon);
        self
    }

    /// Convert a credential to bullet glyphs before passing it into the layout tree.
    pub fn with_obscured_input(mut self) -> Self {
        if self.input_secret.is_none()
            && let Widget::Input {
                value,
                multiline: false,
                ..
            } = &mut self.widget
        {
            let masked = ObscuredInput::mask(value);
            self.input_secret = Some(Box::new(ObscuredInput(std::mem::replace(value, masked))));
        }
        self
    }

    /// Exclude this subtree from the platform accessibility tree.
    pub fn with_semantics_excluded(mut self) -> Self {
        self.semantics_excluded = true;
        self
    }

    /// Exclude this subtree from input and focus without changing its styling
    /// or whether its semantic nodes are exposed.
    pub fn with_input_excluded(mut self) -> Self {
        self.input_excluded = true;
        self
    }

    /// Stop pointer hits at this view's bounds without creating an action or
    /// focus target. Descendants above it in paint order can still receive input.
    pub fn with_pointer_barrier(mut self) -> Self {
        self.pointer_barrier = true;
        self
    }

    /// Limits pointer hits to this view's bounds without clipping its painting.
    pub fn with_pointer_clip(mut self) -> Self {
        self.pointer_clip = true;
        self
    }

    /// Mark a subtree whose automatic reference scrollbars are reattached
    /// when this owner changes and their nonzero scroll positions are restored.
    pub fn with_scrollbar_owner(mut self, owner: impl Into<Key>) -> Self {
        self.scrollbar_owner = Some(owner.into());
        self
    }

    /// Remember only these scroll offsets across removal of their child trees.
    pub fn with_retained_scroll_keys(mut self, keys: impl IntoIterator<Item = Key>) -> Self {
        self.retained_scroll_keys = Some(keys.into_iter().collect());
        self
    }

    pub fn with_clip_radii(mut self, radii: CornerRadii) -> Self {
        self.clip_radii = Some(radii);
        self
    }

    pub fn with_shape_clip_behavior(mut self, behavior: ShapeClipBehavior) -> Self {
        self.shape_clip_behavior = behavior;
        self
    }

    /// Clip painting and pointer hits to this view's rectangular bounds.
    pub fn with_hard_clip_rect(mut self) -> Self {
        self.hard_clip_rect = true;
        self
    }

    /// Render and interact with this slider as a vertical split handle.
    pub fn with_split_handle(self, offset: f32) -> Self {
        self.with_split_handle_style(offset, SplitHandleStyle::Standard)
    }

    pub fn with_split_handle_style(mut self, offset: f32, style: SplitHandleStyle) -> Self {
        self.split_handle_style = style;
        self.split_handle = true;
        self.split_handle_offset = Some(offset);
        self
    }

    pub fn with_surface_border(mut self, color: ColorRole, width: f32, alpha: f32) -> Self {
        self.surface_border = Some(SurfaceBorder {
            color,
            width,
            alpha,
        });
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }
}
