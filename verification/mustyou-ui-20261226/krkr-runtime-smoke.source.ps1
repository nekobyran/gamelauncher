param(
    [string]$LauncherExe = 'D:\vibecoding\release\gamelaucher_must_you\windows\release\v1.3.0\gamelaucher_must_you.exe'
)
$ErrorActionPreference = 'Stop'
$root = 'D:\vibecoding\project\gamelaucher'
$launcherExe = $LauncherExe
$engineDll = 'C:\Users\Administrator\AppData\Roaming\org.github.gamelauncher\Game Launcher\components\engine\krkr\1.1.0\windows\x64\engine_api.dll'
$gamePath = 'D:\vibecoding\project\gamelaucher\resource\test-games\krkr\kag3-demo-runtime'
$runId = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$work = Join-Path $root "verification\mustyou-ui-20261226\krkr-runtime-$runId"
$isolatedRuntime = Join-Path ([IO.Path]::GetTempPath()) "MustYouKrkrSmoke-$runId"
$steps = [System.Collections.Generic.List[string]]::new()

if (-not (Test-Path -LiteralPath $launcherExe -PathType Leaf)) { throw "launcher missing: $launcherExe" }
if (-not (Test-Path -LiteralPath $engineDll -PathType Leaf)) { throw "engine dll missing: $engineDll" }
if (-not (Test-Path -LiteralPath (Join-Path $gamePath 'startup.tjs') -PathType Leaf)) { throw "KRKR fixture missing: $gamePath" }

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$drawingAssembly = [System.Drawing.Bitmap].Assembly.Location
$drawingDirectory = Split-Path -Parent $drawingAssembly
$drawingReferences = @(
    $drawingAssembly,
    (Join-Path $drawingDirectory 'System.Private.Windows.Core.dll'),
    (Join-Path $drawingDirectory 'System.Private.Windows.GdiPlus.dll')
)
Add-Type -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class MustYouKrkrNative
{
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int command);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hWnd, ref POINT point);
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X; public int Y; }

    public static bool Activate(IntPtr hwnd)
    {
        SetWindowPos(hwnd, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040);
        ShowWindow(hwnd, 9);
        return SetForegroundWindow(hwnd);
    }

    public static void Unpin(IntPtr hwnd)
    {
        SetWindowPos(hwnd, new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040);
    }

    public static void ClickAt(double x, double y)
    {
        if (!SetCursorPos((int)Math.Round(x), (int)Math.Round(y))) throw new InvalidOperationException("SetCursorPos failed");
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    }

    public static void TapKey(byte virtualKey)
    {
        keybd_event(virtualKey, 0, 0, UIntPtr.Zero);
        keybd_event(virtualKey, 0, 2, UIntPtr.Zero);
    }

    public static void Capture(IntPtr hwnd, string path)
    {
        RECT rect;
        if (!GetWindowRect(hwnd, out rect)) throw new InvalidOperationException("GetWindowRect failed");
        int width = rect.Right - rect.Left;
        int height = rect.Bottom - rect.Top;
        if (width <= 0 || height <= 0) throw new InvalidOperationException("invalid window bounds");
        using (Bitmap bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb))
        using (Graphics graphics = Graphics.FromImage(bitmap))
        {
            IntPtr hdc = graphics.GetHdc();
            bool printed;
            try { printed = PrintWindow(hwnd, hdc, 2); }
            finally { graphics.ReleaseHdc(hdc); }
            if (!printed) throw new InvalidOperationException("PrintWindow failed");
            bitmap.Save(path, ImageFormat.Png);
        }
    }

    public static double[] ClientCenter(IntPtr hwnd)
    {
        RECT rect;
        if (!GetClientRect(hwnd, out rect)) throw new InvalidOperationException("GetClientRect failed");
        POINT point = new POINT();
        point.X = (rect.Right - rect.Left) / 2;
        point.Y = (rect.Bottom - rect.Top) / 2;
        if (!ClientToScreen(hwnd, ref point)) throw new InvalidOperationException("ClientToScreen failed");
        return new double[] { point.X, point.Y };
    }
}
'@ -ReferencedAssemblies $drawingReferences

function Wait-MainWindow {
    param([System.Diagnostics.Process]$Process, [int]$TimeoutMilliseconds = 15000)
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMilliseconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $Process.Refresh()
        if ($Process.HasExited) { throw "launcher exited early with code $($Process.ExitCode)" }
        if ($Process.MainWindowHandle -ne [IntPtr]::Zero) { return $Process.MainWindowHandle }
        Start-Sleep -Milliseconds 100
    }
    throw 'launcher main window did not appear'
}

function Find-Named {
    param(
        [System.Diagnostics.Process]$Process,
        [string]$Name,
        [int]$TimeoutMilliseconds = 8000
    )
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMilliseconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $Process.Refresh()
        if ($Process.HasExited) { throw "launcher exited while waiting for $Name" }
        $hwnd = $Process.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero) {
            $elementRoot = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
            $condition = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty,
                $Name
            )
            $found = $elementRoot.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants,
                $condition
            )
            if ($null -ne $found) { return $found }
        }
        Start-Sleep -Milliseconds 100
    }
    throw "timed out waiting for control: $Name"
}

function Wait-ImageControl {
    param([System.Diagnostics.Process]$Process, [int]$TimeoutMilliseconds = 60000)
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMilliseconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $Process.Refresh()
        if ($Process.HasExited) { throw "launcher exited while waiting for rendered engine image" }
        $hwnd = $Process.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero) {
            $elementRoot = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
            $condition = [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::Image
            )
            $found = $elementRoot.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants,
                $condition
            )
            if ($null -ne $found) { return $found }
        }
        Start-Sleep -Milliseconds 150
    }
    throw 'timed out waiting for rendered engine image'
}

function Wait-TextContaining {
    param(
        [System.Diagnostics.Process]$Process,
        [string]$Needle,
        [int]$TimeoutMilliseconds = 3000
    )
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMilliseconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $Process.Refresh()
        if ($Process.HasExited) { return $null }
        $hwnd = $Process.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero) {
            $elementRoot = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
            $all = $elementRoot.FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition
            )
            foreach ($node in $all) {
                if ($node.Current.Name -like "*$Needle*") { return $node.Current.Name }
            }
        }
        Start-Sleep -Milliseconds 100
    }
    return $null
}

function Invoke-Named {
    param([System.Diagnostics.Process]$Process, [string]$Name)
    $element = Find-Named -Process $Process -Name $Name
    try {
        $pattern = $element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $pattern.Invoke()
        return
    }
    catch {}
    $bounds = $element.Current.BoundingRectangle
    if ($bounds.Width -le 0 -or $bounds.Height -le 0 -or $bounds.IsEmpty) {
        throw "control has no invoke pattern or visible bounds: $Name"
    }
    $Process.Refresh()
    $null = [MustYouKrkrNative]::Activate($Process.MainWindowHandle)
    Start-Sleep -Milliseconds 150
    [MustYouKrkrNative]::ClickAt(
        $bounds.Left + $bounds.Width / 2.0,
        $bounds.Top + $bounds.Height / 2.0
    )
    Start-Sleep -Milliseconds 350
    [MustYouKrkrNative]::Unpin($Process.MainWindowHandle)
}

function Save-Window {
    param([System.Diagnostics.Process]$Process, [string]$Name)
    $Process.Refresh()
    $path = Join-Path $work $Name
    [MustYouKrkrNative]::Capture($Process.MainWindowHandle, $path)
    return $path
}

function Get-ImageEvidence {
    param([string]$Path)
    $bitmap = [System.Drawing.Bitmap]::new($Path)
    try {
        $colors = [System.Collections.Generic.HashSet[int]]::new()
        $nonBlack = 0
        $sample = [System.Collections.Generic.List[int]]::new()
        for ($y = 0; $y -lt $bitmap.Height; $y += 3) {
            for ($x = 0; $x -lt $bitmap.Width; $x += 3) {
                $pixel = $bitmap.GetPixel($x, $y)
                $sum = [int]$pixel.R + [int]$pixel.G + [int]$pixel.B
                if ($sum -gt 32) { $nonBlack++ }
                $quantized = (([int]$pixel.R -shr 4) -shl 8) -bor (([int]$pixel.G -shr 4) -shl 4) -bor ([int]$pixel.B -shr 4)
                $null = $colors.Add($quantized)
                $sample.Add($pixel.ToArgb())
            }
        }
        return [pscustomobject]@{
            width = $bitmap.Width
            height = $bitmap.Height
            distinctColors = $colors.Count
            nonBlackSamples = $nonBlack
            samples = $sample.ToArray()
        }
    }
    finally {
        $bitmap.Dispose()
    }
}

function Compare-ImageEvidence {
    param($Before, $After)
    if ($Before.samples.Length -ne $After.samples.Length) { return $Before.samples.Length }
    $changed = 0
    for ($i = 0; $i -lt $Before.samples.Length; $i++) {
        if ($Before.samples[$i] -ne $After.samples[$i]) { $changed++ }
    }
    return $changed
}

function Get-EngineModules {
    param([System.Diagnostics.Process]$Process)
    $Process.Refresh()
    if ($Process.HasExited) { return @() }
    return @($Process.Modules | Where-Object { $_.ModuleName -ieq 'engine_api.dll' })
}

$launcher = $null
$oldAppData = $env:APPDATA
$oldEngineApi = $env:GAMELAUNCHER_KRKR_ENGINE_API
try {
    New-Item -ItemType Directory -Path $work -Force | Out-Null
    $isolatedBin = Join-Path $isolatedRuntime 'bin'
    $isolatedCwd = Join-Path $isolatedRuntime 'working'
    $isolatedExe = Join-Path $isolatedBin 'gamelaucher_must_you.exe'
    New-Item -ItemType Directory -Path $isolatedBin -Force | Out-Null
    New-Item -ItemType Directory -Path $isolatedCwd -Force | Out-Null
    Copy-Item -LiteralPath $launcherExe -Destination $isolatedExe -Force
    $appData = Join-Path $isolatedRuntime 'appdata'
    $libraryDir = Join-Path $appData 'GameLauncher\mustyou'
    New-Item -ItemType Directory -Path $libraryDir -Force | Out-Null
    @{ games = @(@{ title = 'KRKR Runtime Smoke'; path = $gamePath; engine = 'kr2'; launch_target = $null }) } |
        ConvertTo-Json -Depth 8 |
        Set-Content -LiteralPath (Join-Path $libraryDir 'library.json') -Encoding UTF8

    $env:APPDATA = $appData
    $env:GAMELAUNCHER_KRKR_ENGINE_API = $engineDll
    $launcher = Start-Process -FilePath $isolatedExe -WorkingDirectory $isolatedCwd -PassThru
    $env:APPDATA = $oldAppData
    $env:GAMELAUNCHER_KRKR_ENGINE_API = $oldEngineApi

    $null = Wait-MainWindow -Process $launcher
    $null = Find-Named -Process $launcher -Name '启动已选游戏'
    $homePath = Save-Window -Process $launcher -Name '00-library.png'
    $steps.Add('library loaded from isolated APPDATA')

    Invoke-Named -Process $launcher -Name '启动已选游戏'
    Start-Sleep -Milliseconds 250
    $bootPath = Save-Window -Process $launcher -Name '01-boot-or-early-game.png'

    $module = $null
    $moduleDeadline = [DateTime]::UtcNow.AddSeconds(20)
    while ([DateTime]::UtcNow -lt $moduleDeadline) {
        if ($launcher.HasExited) { throw "launcher exited while loading embedded engine: $($launcher.ExitCode)" }
        $module = Get-EngineModules -Process $launcher
        if ($module.Count -gt 0) { break }
        $errorText = Wait-TextContaining -Process $launcher -Needle 'Engine Error' -TimeoutMilliseconds 150
        if ($null -ne $errorText) { throw 'embedded engine displayed Engine Error instead of running' }
        Start-Sleep -Milliseconds 200
    }
    if ($module.Count -eq 0) {
        $logText = Save-Window -Process $launcher -Name 'engine-not-loaded.png'
        throw "engine_api.dll was not loaded in the launcher process; see $logText"
    }
    $steps.Add('engine_api.dll loaded inside launcher process')

    $image = Wait-ImageControl -Process $launcher -TimeoutMilliseconds 60000
    Start-Sleep -Milliseconds 350
    $firstPath = Save-Window -Process $launcher -Name '02-engine-first-frame.png'
    $firstEvidence = Get-ImageEvidence -Path $firstPath
    if ($firstEvidence.distinctColors -lt 8 -or $firstEvidence.nonBlackSamples -lt 1000) {
        throw "rendered engine frame is not a visible game image: colors=$($firstEvidence.distinctColors) nonBlack=$($firstEvidence.nonBlackSamples)"
    }
    $steps.Add('rendered RasterImage exposed through accessibility and non-empty game pixels captured')
    Start-Sleep -Milliseconds 900
    $idlePath = Save-Window -Process $launcher -Name '02b-idle-later.png'
    $idleEvidence = Get-ImageEvidence -Path $idlePath
    $changedWhileIdle = Compare-ImageEvidence -Before $firstEvidence -After $idleEvidence
    $steps.Add("idle frame sampled again without input; sampled pixels changed=$changedWhileIdle")

    $bounds = $image.Current.BoundingRectangle
    $clickCenter = [MustYouKrkrNative]::ClientCenter($launcher.MainWindowHandle)
    $null = [MustYouKrkrNative]::Activate($launcher.MainWindowHandle)
    Start-Sleep -Milliseconds 150
    $centerX = $clickCenter[0]
    $centerY = $clickCenter[1]
    [MustYouKrkrNative]::ClickAt($centerX, $centerY)
    Start-Sleep -Milliseconds 180
    [MustYouKrkrNative]::TapKey(0x0D)
    Start-Sleep -Milliseconds 650
    [MustYouKrkrNative]::Unpin($launcher.MainWindowHandle)
    $inputPath = Save-Window -Process $launcher -Name '03-after-pointer-and-enter.png'
    $inputEvidence = Get-ImageEvidence -Path $inputPath
    $changedAfterInput = Compare-ImageEvidence -Before $firstEvidence -After $inputEvidence
    if ($launcher.HasExited) { throw 'launcher exited after pointer/keyboard input' }
    $steps.Add("real pointer/Enter input sent; sampled pixels changed=$changedAfterInput")
    Start-Sleep -Milliseconds 1400
    $settledPath = Save-Window -Process $launcher -Name '03b-after-input-settled.png'
    $settledEvidence = Get-ImageEvidence -Path $settledPath
    $changedAfterSettle = Compare-ImageEvidence -Before $inputEvidence -After $settledEvidence
    $steps.Add("post-input frame sampled again after settle; sampled pixels changed=$changedAfterSettle")

    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($launcher.Id)" | Select-Object -ExpandProperty Name)
    $external = @($children | Where-Object { $_ -match '^(krkr2?|krkrz|krkrsdl2)\.exe$' })
    if ($external.Count -gt 0) { throw "external KRKR runtime was spawned: $($external -join ', ')" }
    $steps.Add('no external KRKR executable child process was spawned')

    Invoke-Named -Process $launcher -Name '打开游戏功能菜单'
    Start-Sleep -Milliseconds 450
    $expandedPath = Save-Window -Process $launcher -Name '04-runtime-menu-expanded.png'
    Invoke-Named -Process $launcher -Name '结束会话'
    $null = Find-Named -Process $launcher -Name '启动已选游戏' -TimeoutMilliseconds 10000
    Start-Sleep -Milliseconds 350
    $returnedPath = Save-Window -Process $launcher -Name '05-returned-to-library.png'
    $moduleAfter = @(Get-EngineModules -Process $launcher)
    $moduleUnloaded = $moduleAfter.Count -eq 0
    $steps.Add("runtime menu closed the session and returned to library; engine module unloaded=$moduleUnloaded")

    $result = [ordered]@{
        status = 'passed'
        generatedAt = (Get-Date).ToString('o')
        launcherExe = $launcherExe
        launcherSha256 = (Get-FileHash -LiteralPath $launcherExe -Algorithm SHA256).Hash
        engineDll = $engineDll
        engineDllSha256 = (Get-FileHash -LiteralPath $engineDll -Algorithm SHA256).Hash
        gamePath = $gamePath
        workDirectory = Join-Path $root 'verification\mustyou-ui-20261226\krkr-runtime'
        moduleLoadedDuringRuntime = $true
        moduleUnloadedAfterReturn = $moduleUnloaded
        externalKrkrChildren = $external
        uiaImageBounds = [ordered]@{
            left = $bounds.Left
            top = $bounds.Top
            width = $bounds.Width
            height = $bounds.Height
        }
        clickCenter = [ordered]@{
            x = $centerX
            y = $centerY
        }
        firstFrame = [ordered]@{
            width = $firstEvidence.width
            height = $firstEvidence.height
            distinctColors = $firstEvidence.distinctColors
            nonBlackSamples = $firstEvidence.nonBlackSamples
        }
        idleLater = [ordered]@{
            changedSamplesFromFirst = $changedWhileIdle
        }
        afterInput = [ordered]@{
            width = $inputEvidence.width
            height = $inputEvidence.height
            distinctColors = $inputEvidence.distinctColors
            nonBlackSamples = $inputEvidence.nonBlackSamples
            changedSamples = $changedAfterInput
        }
        afterInputSettled = [ordered]@{
            changedSamplesFromImmediateInput = $changedAfterSettle
        }
        screenshots = [ordered]@{
            library = '00-library.png'
            bootOrEarly = '01-boot-or-early-game.png'
            firstFrame = '02-engine-first-frame.png'
            idleLater = '02b-idle-later.png'
            afterInput = '03-after-pointer-and-enter.png'
            afterInputSettled = '03b-after-input-settled.png'
            menuExpanded = '04-runtime-menu-expanded.png'
            returned = '05-returned-to-library.png'
        }
        steps = $steps.ToArray()
    }
    $result | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $work 'krkr-runtime.json') -Encoding UTF8
    $latest = Join-Path $root 'verification\mustyou-ui-20261226\krkr-runtime'
    if (Test-Path -LiteralPath $latest) {
        $latestResolved = [IO.Path]::GetFullPath($latest)
        $expectedLatest = [IO.Path]::GetFullPath((Join-Path $root 'verification\mustyou-ui-20261226\krkr-runtime'))
        if ($latestResolved -ne $expectedLatest) { throw "unexpected latest evidence target: $latestResolved" }
        Remove-Item -LiteralPath $latestResolved -Recurse -Force
    }
    Move-Item -LiteralPath $work -Destination $latest
    Write-Output "PASS $latest"
}
finally {
    $env:APPDATA = $oldAppData
    $env:GAMELAUNCHER_KRKR_ENGINE_API = $oldEngineApi
    if ($null -ne $launcher) {
        try {
            $launcher.Refresh()
            if (!$launcher.HasExited) {
                $null = $launcher.CloseMainWindow()
                if (!$launcher.WaitForExit(2500)) { $launcher.Kill(); $launcher.WaitForExit(3000) }
            }
        }
        catch {}
    }
    if (Test-Path -LiteralPath $isolatedRuntime) {
        $resolvedIsolated = [IO.Path]::GetFullPath($isolatedRuntime)
        $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
        if ($resolvedIsolated.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $resolvedIsolated -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
