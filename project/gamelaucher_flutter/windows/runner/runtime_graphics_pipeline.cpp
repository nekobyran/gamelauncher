#include "runtime_graphics_pipeline.h"

#include <d3d11.h>
#include <d3d11_4.h>
#include <d3dcompiler.h>
#include <dxgi1_6.h>
#include <roapi.h>
#include <tlhelp32.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <wrl/client.h>

#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstring>
#include <memory>
#include <mutex>
#include <optional>
#include <sstream>
#include <thread>
#include <unordered_set>
#include <utility>
#include <vector>

namespace runtime_graphics_pipeline {
namespace {

using Microsoft::WRL::ComPtr;
using namespace std::chrono_literals;
using winrt::Windows::Graphics::Capture::Direct3D11CaptureFrame;
using winrt::Windows::Graphics::Capture::Direct3D11CaptureFramePool;
using winrt::Windows::Graphics::Capture::GraphicsCaptureItem;
using winrt::Windows::Graphics::Capture::GraphicsCaptureSession;
using winrt::Windows::Graphics::DirectX::DirectXPixelFormat;
using winrt::Windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
using Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess;

constexpr wchar_t kOutputWindowClass[] =
    L"GameLaucherRuntimeGraphicsOutputWindow";
constexpr char kBackendName[] = "windows-graphics-capture-d3d11";
constexpr size_t kTextureRingSize = 3;
// Evidence sampling is opt-in. Sample often enough to prove changing output on
// low-FPS compatibility workloads without making GPU readback a per-frame cost.
constexpr uint64_t kEvidenceSampleInterval = 60;
constexpr uint32_t kMaxDeviceRecoveryAttempts = 2;

struct FrameTextureSlot {
  ComPtr<ID3D11Texture2D> texture;
  ComPtr<ID3D11ShaderResourceView> view;
};

struct DiagnosticReadback {
  ComPtr<ID3D11Texture2D> staging;
  ComPtr<ID3D11Query> completion;
  UINT width = 0;
  UINT height = 0;
  DXGI_FORMAT format = DXGI_FORMAT_UNKNOWN;
  bool pending = false;
};

constexpr char kShaderSource[] = R"hlsl(
Texture2D previousFrame : register(t0);
Texture2D currentFrame : register(t1);
SamplerState frameSampler : register(s0);

cbuffer PipelineParameters : register(b0) {
  float2 sourceTexel;
  float2 outputTexel;
  float sharpness;
  uint upscaleMode;
  uint interpolationMode;
  float blendAlpha;
};

static const uint UPSCALE_LINEAR = 0;
static const uint UPSCALE_NEAREST = 1;
static const uint UPSCALE_SHARP_3X3 = 2;
static const uint UPSCALE_EDGE_ADAPTIVE = 3;
static const uint UPSCALE_LANCZOS2 = 4;

static const uint INTERPOLATION_OFF = 0;
static const uint INTERPOLATION_FRAME_BLEND = 1;
static const uint INTERPOLATION_MOTION_ADAPTIVE = 2;
static const uint INTERPOLATION_BLOCK_MOTION = 3;

struct VertexOutput {
  float4 position : SV_Position;
  float2 uv : TEXCOORD0;
};

VertexOutput VertexMain(uint vertexId : SV_VertexID) {
  VertexOutput output;
  float2 uv = float2((vertexId << 1) & 2, vertexId & 2);
  output.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
  output.uv = uv;
  return output;
}

float Luma(float3 color) {
  return dot(color, float3(0.2126, 0.7152, 0.0722));
}

float3 RawSample(Texture2D frame, float2 uv) {
  return frame.Sample(frameSampler, uv).rgb;
}

float3 CrossSharpen(Texture2D frame, float2 uv, float3 center) {
  float3 north = RawSample(frame, uv + float2(0.0, -sourceTexel.y));
  float3 south = RawSample(frame, uv + float2(0.0, sourceTexel.y));
  float3 west = RawSample(frame, uv + float2(-sourceTexel.x, 0.0));
  float3 east = RawSample(frame, uv + float2(sourceTexel.x, 0.0));
  float3 localMin = min(center, min(min(north, south), min(west, east)));
  float3 localMax = max(center, max(max(north, south), max(west, east)));
  float3 localRange = max(localMax - localMin, 1.0 / 255.0);
  float3 contrastWeight = saturate(1.0 - localRange * 1.5);
  float3 unsharp = center - (north + south + west + east) * 0.25;
  float3 sharpened = center + unsharp * sharpness * contrastWeight;
  return clamp(sharpened, localMin, localMax);
}

float3 EdgeAdaptiveResample(Texture2D frame, float2 uv) {
  float3 center = RawSample(frame, uv);
  float3 north = RawSample(frame, uv + float2(0.0, -sourceTexel.y));
  float3 south = RawSample(frame, uv + float2(0.0, sourceTexel.y));
  float3 west = RawSample(frame, uv + float2(-sourceTexel.x, 0.0));
  float3 east = RawSample(frame, uv + float2(sourceTexel.x, 0.0));
  float2 gradient =
      float2(Luma(east) - Luma(west), Luma(south) - Luma(north));
  float inverseGradientLength =
      rsqrt(max(dot(gradient, gradient), 1.0 / 65536.0));
  float2 gradientDirection = gradient * inverseGradientLength;
  float2 edgeDirection =
      float2(-gradientDirection.y, gradientDirection.x);
  float2 edgeOffset = edgeDirection * sourceTexel * 0.5;
  float2 crossOffset = gradientDirection * sourceTexel * 0.5;
  float3 alongNegative = RawSample(frame, uv - edgeOffset);
  float3 alongPositive = RawSample(frame, uv + edgeOffset);
  float3 acrossNegative = RawSample(frame, uv - crossOffset);
  float3 acrossPositive = RawSample(frame, uv + crossOffset);
  float3 edgeFiltered =
      (alongNegative + center * 2.0 + alongPositive) * 0.25;
  float3 crossDetail =
      center - (acrossNegative + acrossPositive) * 0.5;
  float edgeStrength = saturate(length(gradient) * 4.0);
  float upscaleAmount = saturate(
      1.0 - min(outputTexel.x / sourceTexel.x,
                outputTexel.y / sourceTexel.y));
  float3 result = edgeFiltered +
      crossDetail * sharpness *
          lerp(0.35, 1.0, max(edgeStrength, upscaleAmount));
  float3 localMin = min(center, min(min(north, south), min(west, east)));
  float3 localMax = max(center, max(max(north, south), max(west, east)));
  return clamp(result, localMin, localMax);
}

float Lanczos2Weight(float distance) {
  float x = abs(distance);
  if (x < 0.0001) {
    return 1.0;
  }
  if (x >= 2.0) {
    return 0.0;
  }
  float piX = 3.14159265359 * x;
  return sin(piX) * sin(piX * 0.5) / (piX * piX * 0.5);
}

float3 Lanczos2Resample(Texture2D frame, float2 uv) {
  float2 sourcePosition = uv / sourceTexel - 0.5;
  float2 sourceBase = floor(sourcePosition);
  float2 fraction = sourcePosition - sourceBase;
  float3 accumulated = float3(0.0, 0.0, 0.0);
  float totalWeight = 0.0;
  [unroll]
  for (int y = -1; y <= 2; ++y) {
    float weightY = Lanczos2Weight((float)y - fraction.y);
    [unroll]
    for (int x = -1; x <= 2; ++x) {
      float weight =
          Lanczos2Weight((float)x - fraction.x) * weightY;
      float2 sampleUv =
          (sourceBase + float2((float)x, (float)y) + 0.5) * sourceTexel;
      accumulated += RawSample(frame, sampleUv) * weight;
      totalWeight += weight;
    }
  }
  return accumulated / max(totalWeight, 0.0001);
}

float3 UpscaleSample(Texture2D frame, float2 uv) {
  float3 center = RawSample(frame, uv);
  if (upscaleMode == UPSCALE_EDGE_ADAPTIVE) {
    center = EdgeAdaptiveResample(frame, uv);
  } else if (upscaleMode == UPSCALE_LANCZOS2) {
    center = Lanczos2Resample(frame, uv);
  }
  if (upscaleMode == UPSCALE_SHARP_3X3 && sharpness > 0.0001) {
    center = CrossSharpen(frame, uv, center);
  }
  return center;
}

float3 LinearFrameBlend(float2 uv) {
  float3 previousColor = UpscaleSample(previousFrame, uv);
  float3 currentColor = UpscaleSample(currentFrame, uv);
  return lerp(previousColor, currentColor, blendAlpha);
}

float3 MotionAdaptiveDeghost(float2 uv) {
  float3 previousColor = UpscaleSample(previousFrame, uv);
  float3 currentColor = UpscaleSample(currentFrame, uv);
  float3 north =
      RawSample(currentFrame, uv + float2(0.0, -sourceTexel.y));
  float3 south =
      RawSample(currentFrame, uv + float2(0.0, sourceTexel.y));
  float3 west =
      RawSample(currentFrame, uv + float2(-sourceTexel.x, 0.0));
  float3 east =
      RawSample(currentFrame, uv + float2(sourceTexel.x, 0.0));
  float3 currentMin =
      min(currentColor, min(min(north, south), min(west, east)));
  float3 currentMax =
      max(currentColor, max(max(north, south), max(west, east)));
  float3 clippedPrevious = clamp(previousColor, currentMin, currentMax);
  float motionAmount = smoothstep(
      1.0 / 255.0, 0.18, abs(Luma(currentColor) - Luma(previousColor)));
  float3 linearBlend = lerp(previousColor, currentColor, blendAlpha);
  float3 deghostedBlend = lerp(clippedPrevious, currentColor, blendAlpha);
  return lerp(linearBlend, deghostedBlend, motionAmount);
}

void TestMotionCandidate(float2 uv,
                         float2 candidateOffset,
                         float3 currentCenter,
                         float3 currentNorth,
                         float3 currentSouth,
                         float3 currentWest,
                         float3 currentEast,
                         inout float bestError,
                         inout float2 bestOffset) {
  float2 candidateUv = uv + candidateOffset;
  float3 candidateCenter = RawSample(previousFrame, candidateUv);
  float3 candidateNorth =
      RawSample(previousFrame, candidateUv - float2(0.0, sourceTexel.y));
  float3 candidateSouth =
      RawSample(previousFrame, candidateUv + float2(0.0, sourceTexel.y));
  float3 candidateWest =
      RawSample(previousFrame, candidateUv - float2(sourceTexel.x, 0.0));
  float3 candidateEast =
      RawSample(previousFrame, candidateUv + float2(sourceTexel.x, 0.0));
  float3 centerDelta = candidateCenter - currentCenter;
  float3 northDelta = candidateNorth - currentNorth;
  float3 southDelta = candidateSouth - currentSouth;
  float3 westDelta = candidateWest - currentWest;
  float3 eastDelta = candidateEast - currentEast;
  float error = (dot(centerDelta, centerDelta) * 2.0 +
                 dot(northDelta, northDelta) +
                 dot(southDelta, southDelta) +
                 dot(westDelta, westDelta) +
                 dot(eastDelta, eastDelta)) /
                6.0;
  if (error < bestError) {
    bestError = error;
    bestOffset = candidateOffset;
  }
}

float3 BlockMotionCompensatedBlend(float2 uv) {
  float3 currentColor = RawSample(currentFrame, uv);
  float3 previousColor = RawSample(previousFrame, uv);
  float3 currentNorth =
      RawSample(currentFrame, uv - float2(0.0, sourceTexel.y));
  float3 currentSouth =
      RawSample(currentFrame, uv + float2(0.0, sourceTexel.y));
  float3 currentWest =
      RawSample(currentFrame, uv - float2(sourceTexel.x, 0.0));
  float3 currentEast =
      RawSample(currentFrame, uv + float2(sourceTexel.x, 0.0));
  float bestError = 1000000.0;
  float2 bestOffset = float2(0.0, 0.0);
  TestMotionCandidate(uv, float2(0.0, 0.0), currentColor, currentNorth,
                      currentSouth, currentWest, currentEast, bestError,
                      bestOffset);
  TestMotionCandidate(uv, float2(-sourceTexel.x, 0.0), currentColor,
                      currentNorth, currentSouth, currentWest, currentEast,
                      bestError, bestOffset);
  TestMotionCandidate(uv, float2(sourceTexel.x, 0.0), currentColor,
                      currentNorth, currentSouth, currentWest, currentEast,
                      bestError, bestOffset);
  TestMotionCandidate(uv, float2(0.0, -sourceTexel.y), currentColor,
                      currentNorth, currentSouth, currentWest, currentEast,
                      bestError, bestOffset);
  TestMotionCandidate(uv, float2(0.0, sourceTexel.y), currentColor,
                      currentNorth, currentSouth, currentWest, currentEast,
                      bestError, bestOffset);
  TestMotionCandidate(uv, float2(-sourceTexel.x, -sourceTexel.y),
                      currentColor, currentNorth, currentSouth, currentWest,
                      currentEast, bestError, bestOffset);
  TestMotionCandidate(uv, float2(sourceTexel.x, -sourceTexel.y),
                      currentColor, currentNorth, currentSouth, currentWest,
                      currentEast, bestError, bestOffset);
  TestMotionCandidate(uv, float2(-sourceTexel.x, sourceTexel.y),
                      currentColor, currentNorth, currentSouth, currentWest,
                      currentEast, bestError, bestOffset);
  TestMotionCandidate(uv, float2(sourceTexel.x, sourceTexel.y),
                      currentColor, currentNorth, currentSouth, currentWest,
                      currentEast, bestError, bestOffset);
  float2 halfMotion = bestOffset * blendAlpha;
  float3 warpedPrevious =
      UpscaleSample(previousFrame, uv + halfMotion);
  float3 warpedCurrent =
      UpscaleSample(currentFrame, uv - (bestOffset - halfMotion));
  float motionConfidence = saturate(1.0 - bestError * 8.0);
  float3 linearBlend = lerp(previousColor, currentColor, blendAlpha);
  float3 compensatedBlend =
      lerp(warpedPrevious, warpedCurrent, blendAlpha);
  return lerp(linearBlend, compensatedBlend, motionConfidence);
}

float3 TemporalSample(float2 uv) {
  float3 result = float3(0.0, 0.0, 0.0);
  if (interpolationMode == INTERPOLATION_FRAME_BLEND) {
    result = LinearFrameBlend(uv);
  } else if (interpolationMode == INTERPOLATION_MOTION_ADAPTIVE) {
    result = MotionAdaptiveDeghost(uv);
  } else if (interpolationMode == INTERPOLATION_BLOCK_MOTION) {
    result = BlockMotionCompensatedBlend(uv);
  } else {
    result = UpscaleSample(currentFrame, uv);
  }
  return result;
}

float4 PixelMain(VertexOutput input) : SV_Target {
  float3 center = TemporalSample(input.uv);
  return float4(saturate(center), 1.0);
}
)hlsl";

std::mutex g_pipeline_mutex;

std::string HResultMessage(const char* operation, HRESULT result) {
  std::ostringstream stream;
  stream << operation << " failed (HRESULT 0x" << std::hex
         << static_cast<unsigned long>(result) << ")";
  return stream.str();
}

std::string Win32ErrorMessage(const char* operation, DWORD error) {
  std::ostringstream stream;
  stream << operation << " failed (Win32 " << error << ")";
  return stream.str();
}

std::string NormalizeUpscaleMode(const std::string& value) {
  if (value == "nearest" || value == "bilinear" || value == "sharp3x3" ||
      value == "edge-adaptive" || value == "lanczos2") {
    return value;
  }
  return "off";
}

std::string NormalizeInterpolationMode(const std::string& value) {
  if (value == "frame-blend" || value == "motion-adaptive" ||
      value == "block-motion") {
    return value;
  }
  return "off";
}

std::string UpscaleAlgorithm(const std::string& mode) {
  if (mode == "nearest") {
    return "d3d11-nearest-neighbor";
  }
  if (mode == "bilinear") {
    return "d3d11-bilinear";
  }
  if (mode == "sharp3x3") {
    return "d3d11-bilinear-cross-unsharp-local-contrast-clamped";
  }
  if (mode == "edge-adaptive") {
    return "d3d11-gradient-guided-edge-adaptive-resample-sharpen";
  }
  if (mode == "lanczos2") {
    return "d3d11-separable-lanczos2-4x4-resample";
  }
  return "off";
}

std::string InterpolationAlgorithm(const std::string& mode) {
  if (mode == "frame-blend") {
    return "d3d11-adjacent-real-frame-linear-blend-t0.5";
  }
  if (mode == "motion-adaptive") {
    return "d3d11-temporal-neighborhood-clamped-deghost-blend-t0.5";
  }
  if (mode == "block-motion") {
    return "d3d11-local-3x3-cross5-block-search-half-warp-blend-t0.5";
  }
  return "off";
}

enum class UpscaleShaderMode : uint32_t {
  kLinear = 0,
  kNearest = 1,
  kSharp3x3 = 2,
  kEdgeAdaptive = 3,
  kLanczos2 = 4,
};

enum class InterpolationShaderMode : uint32_t {
  kOff = 0,
  kFrameBlend = 1,
  kMotionAdaptive = 2,
  kBlockMotion = 3,
};

UpscaleShaderMode ShaderUpscaleMode(const std::string& mode) {
  if (mode == "nearest") {
    return UpscaleShaderMode::kNearest;
  }
  if (mode == "sharp3x3") {
    return UpscaleShaderMode::kSharp3x3;
  }
  if (mode == "edge-adaptive") {
    return UpscaleShaderMode::kEdgeAdaptive;
  }
  if (mode == "lanczos2") {
    return UpscaleShaderMode::kLanczos2;
  }
  return UpscaleShaderMode::kLinear;
}

InterpolationShaderMode ShaderInterpolationMode(const std::string& mode) {
  if (mode == "frame-blend") {
    return InterpolationShaderMode::kFrameBlend;
  }
  if (mode == "motion-adaptive") {
    return InterpolationShaderMode::kMotionAdaptive;
  }
  if (mode == "block-motion") {
    return InterpolationShaderMode::kBlockMotion;
  }
  return InterpolationShaderMode::kOff;
}

bool EnhancementEnabled(const Options& options) {
  return NormalizeUpscaleMode(options.upscale_mode) != "off" ||
         NormalizeInterpolationMode(options.frame_interpolation_mode) !=
             "off";
}

bool ShouldSampleEvidence(uint64_t frame_count) {
  return frame_count == 1 || frame_count % kEvidenceSampleInterval == 0;
}

std::unordered_set<DWORD> BuildProcessTree(DWORD root_process_id) {
  std::unordered_set<DWORD> process_ids;
  if (root_process_id == 0) {
    return process_ids;
  }
  process_ids.insert(root_process_id);
  std::vector<std::pair<DWORD, DWORD>> relationships;
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot == INVALID_HANDLE_VALUE) {
    return process_ids;
  }
  PROCESSENTRY32W entry = {};
  entry.dwSize = sizeof(entry);
  if (Process32FirstW(snapshot, &entry)) {
    do {
      relationships.emplace_back(entry.th32ProcessID,
                                 entry.th32ParentProcessID);
    } while (Process32NextW(snapshot, &entry));
  }
  CloseHandle(snapshot);
  bool changed = true;
  while (changed) {
    changed = false;
    for (const auto& relation : relationships) {
      if (process_ids.count(relation.second) != 0 &&
          process_ids.insert(relation.first).second) {
        changed = true;
      }
    }
  }
  return process_ids;
}

struct WindowSearchContext {
  const std::unordered_set<DWORD>* process_ids = nullptr;
  HWND excluded_owner = nullptr;
  HWND result = nullptr;
  uint64_t largest_area = 0;
};

BOOL CALLBACK FindGameWindowCallback(HWND window, LPARAM context_value) {
  auto* context = reinterpret_cast<WindowSearchContext*>(context_value);
  if (context == nullptr || context->process_ids == nullptr ||
      window == context->excluded_owner || !IsWindowVisible(window) ||
      GetWindow(window, GW_OWNER) != nullptr) {
    return TRUE;
  }
  DWORD process_id = 0;
  GetWindowThreadProcessId(window, &process_id);
  if (context->process_ids->count(process_id) == 0) {
    return TRUE;
  }
  RECT bounds = {};
  if (!GetWindowRect(window, &bounds)) {
    return TRUE;
  }
  const uint64_t width =
      static_cast<uint64_t>(std::max<LONG>(0, bounds.right - bounds.left));
  const uint64_t height =
      static_cast<uint64_t>(std::max<LONG>(0, bounds.bottom - bounds.top));
  const uint64_t area = width * height;
  if (area > context->largest_area) {
    context->largest_area = area;
    context->result = window;
  }
  return TRUE;
}

HWND FindGameWindow(DWORD process_id, HWND excluded_owner) {
  const auto process_ids = BuildProcessTree(process_id);
  WindowSearchContext context = {&process_ids, excluded_owner, nullptr, 0};
  EnumWindows(FindGameWindowCallback, reinterpret_cast<LPARAM>(&context));
  return context.result;
}

bool IsRelatedForeground(HWND source,
                         HWND overlay,
                         const std::unordered_set<DWORD>& process_ids) {
  const HWND foreground = GetForegroundWindow();
  if (foreground == nullptr || foreground == source || foreground == overlay ||
      IsChild(source, foreground) || IsChild(overlay, foreground)) {
    return true;
  }
  DWORD foreground_process = 0;
  GetWindowThreadProcessId(foreground, &foreground_process);
  return process_ids.count(foreground_process) != 0;
}

ComPtr<IDXGIAdapter1> SelectHighPerformanceAdapter() {
  ComPtr<IDXGIFactory6> factory;
  if (FAILED(CreateDXGIFactory1(IID_PPV_ARGS(factory.GetAddressOf())))) {
    return nullptr;
  }
  for (UINT index = 0;; ++index) {
    ComPtr<IDXGIAdapter1> adapter;
    const HRESULT result = factory->EnumAdapterByGpuPreference(
        index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
        IID_PPV_ARGS(adapter.GetAddressOf()));
    if (result == DXGI_ERROR_NOT_FOUND) {
      break;
    }
    if (FAILED(result)) {
      break;
    }
    DXGI_ADAPTER_DESC1 description = {};
    if (SUCCEEDED(adapter->GetDesc1(&description)) &&
        (description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0) {
      return adapter;
    }
  }
  return nullptr;
}

HRESULT CreateHardwareDevice(ComPtr<ID3D11Device>* device,
                             ComPtr<ID3D11DeviceContext>* context) {
  const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
  const std::array<D3D_FEATURE_LEVEL, 4> levels = {
      D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0,
      D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0};
  D3D_FEATURE_LEVEL selected = D3D_FEATURE_LEVEL_10_0;
  const ComPtr<IDXGIAdapter1> adapter = SelectHighPerformanceAdapter();
  HRESULT result = D3D11CreateDevice(
      adapter.Get(), adapter ? D3D_DRIVER_TYPE_UNKNOWN : D3D_DRIVER_TYPE_HARDWARE,
      nullptr, flags, levels.data(), static_cast<UINT>(levels.size()),
      D3D11_SDK_VERSION, device->GetAddressOf(), &selected,
      context->GetAddressOf());
  if (result == E_INVALIDARG) {
    result = D3D11CreateDevice(
        adapter.Get(),
        adapter ? D3D_DRIVER_TYPE_UNKNOWN : D3D_DRIVER_TYPE_HARDWARE, nullptr,
        flags, levels.data() + 1, static_cast<UINT>(levels.size() - 1),
        D3D11_SDK_VERSION, device->GetAddressOf(), &selected,
        context->GetAddressOf());
  }
  if (SUCCEEDED(result)) {
    ComPtr<ID3D11Multithread> multithread;
    if (SUCCEEDED(context->As(&multithread))) {
      multithread->SetMultithreadProtected(TRUE);
    }
  }
  return result;
}

bool CompileShader(const char* entry,
                   const char* target,
                   ComPtr<ID3DBlob>* bytecode,
                   std::string* error) {
  ComPtr<ID3DBlob> diagnostics;
  const HRESULT result = D3DCompile(
      kShaderSource, std::strlen(kShaderSource), "runtime_graphics_pipeline",
      nullptr, nullptr, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0,
      bytecode->GetAddressOf(), diagnostics.GetAddressOf());
  if (FAILED(result)) {
    if (diagnostics != nullptr) {
      *error = std::string(static_cast<const char*>(diagnostics->GetBufferPointer()),
                           diagnostics->GetBufferSize());
    } else {
      *error = HResultMessage("D3DCompile", result);
    }
    return false;
  }
  return true;
}

double MonitorRefreshRate(HWND window) {
  MONITORINFOEXW monitor = {};
  monitor.cbSize = sizeof(monitor);
  if (!GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                       &monitor)) {
    return 60.0;
  }
  DEVMODEW mode = {};
  mode.dmSize = sizeof(mode);
  if (!EnumDisplaySettingsW(monitor.szDevice, ENUM_CURRENT_SETTINGS, &mode) ||
      mode.dmDisplayFrequency <= 1) {
    return 60.0;
  }
  return static_cast<double>(mode.dmDisplayFrequency);
}

class Pipeline {
 public:
  Pipeline(HWND overlay_window, Options options)
      : overlay_window_(overlay_window), options_(std::move(options)) {
    options_.upscale_mode = NormalizeUpscaleMode(options_.upscale_mode);
    options_.frame_interpolation_mode =
        NormalizeInterpolationMode(options_.frame_interpolation_mode);
    options_.sharpness = std::clamp(options_.sharpness, 0.0f, 1.0f);
    state_.supported = true;
    state_.upscale_capable = true;
    state_.frame_interpolation_capable = true;
    state_.running = true;
    state_.backend = kBackendName;
    state_.process_id = options_.process_id;
    state_.requested_upscale_mode = options_.upscale_mode;
    state_.requested_frame_interpolation_mode =
        options_.frame_interpolation_mode;
    state_.upscale_algorithm = UpscaleAlgorithm(options_.upscale_mode);
    state_.frame_interpolation_algorithm =
        InterpolationAlgorithm(options_.frame_interpolation_mode);
    state_.reason = "starting";
  }

  ~Pipeline() { Stop(); }

  bool Start(std::string* error) {
    try {
      start_time_ = std::chrono::steady_clock::now();
      worker_ = std::thread([this]() { ThreadMain(); });
    } catch (const std::exception& exception) {
      *error = exception.what();
      return false;
    }
    return true;
  }

  void Stop() {
    stop_requested_.store(true);
    frame_condition_.notify_all();
    const DWORD thread_id = worker_thread_id_.load();
    if (thread_id != 0) {
      PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
    }
    if (worker_.joinable() && worker_.get_id() != std::this_thread::get_id()) {
      worker_.join();
    }
  }

  void Configure(Options options) {
    options.upscale_mode = NormalizeUpscaleMode(options.upscale_mode);
    options.frame_interpolation_mode =
        NormalizeInterpolationMode(options.frame_interpolation_mode);
    options.sharpness = std::clamp(options.sharpness, 0.0f, 1.0f);
    {
      std::scoped_lock lock(options_mutex_);
      options_.upscale_mode = options.upscale_mode;
      options_.frame_interpolation_mode = options.frame_interpolation_mode;
      options_.sharpness = options.sharpness;
      options_.evidence_sampling = options.evidence_sampling;
    }
    if (!options.evidence_sampling) {
      std::scoped_lock gpu_lock(gpu_mutex_);
      ResetDiagnosticReadback(&source_diagnostic_readback_);
      ResetDiagnosticReadback(&output_diagnostic_readback_);
    }
    {
      std::scoped_lock lock(state_mutex_);
      const bool upscale_changed =
          state_.requested_upscale_mode != options.upscale_mode;
      const bool interpolation_changed =
          state_.requested_frame_interpolation_mode !=
          options.frame_interpolation_mode;
      state_.requested_upscale_mode = options.upscale_mode;
      state_.requested_frame_interpolation_mode =
          options.frame_interpolation_mode;
      state_.upscale_algorithm = UpscaleAlgorithm(options.upscale_mode);
      state_.frame_interpolation_algorithm =
          InterpolationAlgorithm(options.frame_interpolation_mode);
      if (upscale_changed || options.upscale_mode == "off") {
        state_.upscale_active = false;
      }
      if (interpolation_changed ||
          options.frame_interpolation_mode == "off") {
        state_.frame_interpolation_active = false;
        state_.last_synthetic_from_generation = 0;
        state_.last_synthetic_to_generation = 0;
      }
    }
    frame_condition_.notify_all();
  }

  State GetState() const {
    std::scoped_lock lock(state_mutex_);
    return state_;
  }

 private:
  struct alignas(16) ShaderParameters {
    float source_texel[2];
    float output_texel[2];
    float sharpness;
    uint32_t upscale_mode;
    uint32_t interpolation_mode;
    float blend_alpha;
  };
  static_assert(sizeof(ShaderParameters) == 32,
                "D3D11 constant-buffer layout must match HLSL");

  class CallbackLease {
   public:
    explicit CallbackLease(Pipeline* pipeline)
        : pipeline_(pipeline), entered_(pipeline_->EnterCallback()) {}

    ~CallbackLease() {
      if (entered_) {
        pipeline_->LeaveCallback();
      }
    }

    explicit operator bool() const { return entered_; }

   private:
    Pipeline* pipeline_;
    bool entered_;
  };

  void SetReason(const std::string& reason, bool active) {
    std::scoped_lock lock(state_mutex_);
    state_.reason = reason;
    state_.active = active;
    if (!active) {
      state_.upscale_active = false;
      state_.frame_interpolation_active = false;
    }
  }

  bool InitializePipelineResources(std::string* error) {
    return InitializeD3D(error) && CreateOutputWindow(error) &&
           InitializeCapture(error);
  }

  void ThreadMain() {
    worker_thread_id_.store(GetCurrentThreadId());
    try {
      winrt::init_apartment(winrt::apartment_type::multi_threaded);
      MSG initialize_queue = {};
      PeekMessageW(&initialize_queue, nullptr, WM_USER, WM_USER, PM_NOREMOVE);
      if (!WaitForSourceWindow()) {
        Finish("game-window-not-found");
        return;
      }
      std::string error;
      if (!InitializePipelineResources(&error)) {
        Cleanup();
        Finish(error);
        return;
      }
      std::string terminal_reason;
      while (!stop_requested_.load()) {
        SetReason("active", true);
        if (!RenderLoop()) {
          break;
        }
        if (!RecoverFromDeviceLoss(&terminal_reason)) {
          break;
        }
      }
      Cleanup();
      Finish(!terminal_reason.empty()
                 ? terminal_reason
                 : (stop_requested_.load() ? "stopped" : "capture-ended"));
    } catch (const winrt::hresult_error& exception) {
      Cleanup();
      Finish(HResultMessage("Windows Graphics Capture",
                            exception.code().value));
    } catch (const std::exception& exception) {
      Cleanup();
      Finish(exception.what());
    }
    worker_thread_id_.store(0);
  }

  bool WaitForSourceWindow() {
    SetReason("waiting-for-game-window", false);
    const auto deadline = std::chrono::steady_clock::now() + 30s;
    while (!stop_requested_.load() &&
           std::chrono::steady_clock::now() < deadline) {
      Options options;
      {
        std::scoped_lock lock(options_mutex_);
        options = options_;
      }
      source_window_ = options.source_window;
      if (source_window_ == nullptr || !IsWindow(source_window_)) {
        source_window_ = FindGameWindow(options.process_id, overlay_window_);
      }
      if (source_window_ != nullptr && IsWindow(source_window_)) {
        process_tree_ = BuildProcessTree(options.process_id);
        std::scoped_lock lock(state_mutex_);
        state_.source_window =
            reinterpret_cast<uint64_t>(source_window_);
        return true;
      }
      std::this_thread::sleep_for(50ms);
    }
    return false;
  }

  bool InitializeD3D(std::string* error) {
    HRESULT result = CreateHardwareDevice(&device_, &context_);
    if (FAILED(result)) {
      *error = HResultMessage("Create hardware D3D11 device", result);
      return false;
    }
    ComPtr<IDXGIDevice> dxgi_device;
    result = device_.As(&dxgi_device);
    if (FAILED(result)) {
      *error = HResultMessage("Query IDXGIDevice", result);
      return false;
    }
    result = CreateDirect3D11DeviceFromDXGIDevice(
        dxgi_device.Get(),
        reinterpret_cast<IInspectable**>(winrt::put_abi(winrt_device_)));
    if (FAILED(result)) {
      *error = HResultMessage("CreateDirect3D11DeviceFromDXGIDevice", result);
      return false;
    }
    ComPtr<ID3DBlob> vertex_bytecode;
    ComPtr<ID3DBlob> pixel_bytecode;
    if (!CompileShader("VertexMain", "vs_4_0", &vertex_bytecode, error) ||
        !CompileShader("PixelMain", "ps_4_0", &pixel_bytecode, error)) {
      return false;
    }
    result = device_->CreateVertexShader(
        vertex_bytecode->GetBufferPointer(), vertex_bytecode->GetBufferSize(),
        nullptr, vertex_shader_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("CreateVertexShader", result);
      return false;
    }
    result = device_->CreatePixelShader(
        pixel_bytecode->GetBufferPointer(), pixel_bytecode->GetBufferSize(),
        nullptr, pixel_shader_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("CreatePixelShader", result);
      return false;
    }
    D3D11_BUFFER_DESC constant_desc = {};
    constant_desc.ByteWidth = sizeof(ShaderParameters);
    constant_desc.Usage = D3D11_USAGE_DYNAMIC;
    constant_desc.BindFlags = D3D11_BIND_CONSTANT_BUFFER;
    constant_desc.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
    result = device_->CreateBuffer(&constant_desc, nullptr,
                                   parameters_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("CreateBuffer", result);
      return false;
    }
    D3D11_SAMPLER_DESC sampler = {};
    sampler.AddressU = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampler.AddressV = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampler.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sampler.MaxLOD = D3D11_FLOAT32_MAX;
    sampler.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    result = device_->CreateSamplerState(&sampler,
                                         linear_sampler_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("Create linear sampler", result);
      return false;
    }
    sampler.Filter = D3D11_FILTER_MIN_MAG_MIP_POINT;
    result = device_->CreateSamplerState(&sampler,
                                         point_sampler_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("Create point sampler", result);
      return false;
    }
    return true;
  }

  static LRESULT CALLBACK OutputWindowProc(HWND window,
                                           UINT message,
                                           WPARAM wparam,
                                           LPARAM lparam) {
    if (message == WM_NCHITTEST) {
      return HTTRANSPARENT;
    }
    if (message == WM_ERASEBKGND) {
      return 1;
    }
    if (message == WM_CLOSE) {
      ShowWindow(window, SW_HIDE);
      return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
  }

  bool CreateOutputWindow(std::string* error) {
    WNDCLASSEXW window_class = {};
    window_class.cbSize = sizeof(window_class);
    window_class.hInstance = GetModuleHandleW(nullptr);
    window_class.lpfnWndProc = OutputWindowProc;
    window_class.lpszClassName = kOutputWindowClass;
    window_class.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    if (!RegisterClassExW(&window_class) &&
        GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
      *error = Win32ErrorMessage("Register output window", GetLastError());
      return false;
    }
    MONITORINFO monitor = {};
    monitor.cbSize = sizeof(monitor);
    if (!GetMonitorInfoW(
            MonitorFromWindow(source_window_, MONITOR_DEFAULTTONEAREST),
            &monitor)) {
      *error = Win32ErrorMessage("Get source monitor", GetLastError());
      return false;
    }
    output_bounds_ = monitor.rcMonitor;
    output_window_ = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
        kOutputWindowClass, L"Game Launcher Enhanced Output", WS_POPUP,
        output_bounds_.left, output_bounds_.top,
        output_bounds_.right - output_bounds_.left,
        output_bounds_.bottom - output_bounds_.top, nullptr, nullptr,
        GetModuleHandleW(nullptr), nullptr);
    if (output_window_ == nullptr) {
      *error = Win32ErrorMessage("Create output window", GetLastError());
      return false;
    }
    SetWindowDisplayAffinity(output_window_, WDA_EXCLUDEFROMCAPTURE);
    if (!CreateSwapChain(error)) {
      DestroyWindow(output_window_);
      output_window_ = nullptr;
      return false;
    }
    {
      std::scoped_lock lock(state_mutex_);
      state_.output_window = reinterpret_cast<uint64_t>(output_window_);
      state_.output_width = output_bounds_.right - output_bounds_.left;
      state_.output_height = output_bounds_.bottom - output_bounds_.top;
      state_.display_hz = MonitorRefreshRate(source_window_);
    }
    return true;
  }

  bool CreateSwapChain(std::string* error) {
    ComPtr<IDXGIDevice> dxgi_device;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIFactory2> factory;
    HRESULT result = device_.As(&dxgi_device);
    if (SUCCEEDED(result)) {
      result = dxgi_device->GetAdapter(adapter.GetAddressOf());
    }
    if (SUCCEEDED(result)) {
      result = adapter->GetParent(IID_PPV_ARGS(factory.GetAddressOf()));
    }
    if (FAILED(result)) {
      *error = HResultMessage("Get DXGI factory", result);
      return false;
    }
    DXGI_SWAP_CHAIN_DESC1 description = {};
    description.Width = output_bounds_.right - output_bounds_.left;
    description.Height = output_bounds_.bottom - output_bounds_.top;
    description.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    description.SampleDesc.Count = 1;
    description.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    description.BufferCount = 2;
    description.Scaling = DXGI_SCALING_STRETCH;
    description.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    description.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
    result = factory->CreateSwapChainForHwnd(
        device_.Get(), output_window_, &description, nullptr, nullptr,
        swap_chain_.GetAddressOf());
    if (FAILED(result)) {
      *error = HResultMessage("CreateSwapChainForHwnd", result);
      return false;
    }
    factory->MakeWindowAssociation(output_window_, DXGI_MWA_NO_ALT_ENTER);
    return CreateRenderTarget(error);
  }

  bool CreateRenderTarget(std::string* error) {
    render_target_.Reset();
    ComPtr<ID3D11Texture2D> back_buffer;
    const HRESULT result = swap_chain_->GetBuffer(
        0, IID_PPV_ARGS(back_buffer.GetAddressOf()));
    if (FAILED(result)) {
      *error = HResultMessage("Get swap-chain buffer", result);
      return false;
    }
    const HRESULT view_result = device_->CreateRenderTargetView(
        back_buffer.Get(), nullptr, render_target_.GetAddressOf());
    if (FAILED(view_result)) {
      *error = HResultMessage("CreateRenderTargetView", view_result);
      return false;
    }
    return true;
  }

  bool InitializeCapture(std::string* error) {
    auto interop = winrt::get_activation_factory<GraphicsCaptureItem,
                                                   IGraphicsCaptureItemInterop>();
    HRESULT result = interop->CreateForWindow(
        source_window_, winrt::guid_of<GraphicsCaptureItem>(),
        winrt::put_abi(capture_item_));
    if (FAILED(result)) {
      *error = HResultMessage("Create GraphicsCaptureItem for game window",
                              result);
      return false;
    }
    capture_size_ = capture_item_.Size();
    if (capture_size_.Width <= 0 || capture_size_.Height <= 0) {
      *error = "GraphicsCaptureItem returned an empty game-window size";
      return false;
    }
    frame_pool_ = Direct3D11CaptureFramePool::CreateFreeThreaded(
        winrt_device_, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3,
        capture_size_);
    StartAcceptingCallbacks();
    frame_token_ = frame_pool_.FrameArrived(
        {this, &Pipeline::OnFrameArrived});
    frame_callback_registered_ = true;
    closed_token_ = capture_item_.Closed({this, &Pipeline::OnCaptureClosed});
    closed_callback_registered_ = true;
    capture_session_ = frame_pool_.CreateCaptureSession(capture_item_);
    try {
      capture_session_.IsCursorCaptureEnabled(false);
    } catch (const winrt::hresult_error&) {
      // Cursor exclusion is optional on older supported Windows builds.
    }
    capture_session_.StartCapture();
    {
      std::scoped_lock lock(state_mutex_);
      state_.source_width = capture_size_.Width;
      state_.source_height = capture_size_.Height;
    }
    return true;
  }

  bool EnterCallback() {
    std::scoped_lock lock(callback_mutex_);
    if (!callbacks_accepting_.load()) {
      return false;
    }
    ++callbacks_in_flight_;
    return true;
  }

  void LeaveCallback() {
    std::scoped_lock lock(callback_mutex_);
    if (callbacks_in_flight_ > 0) {
      --callbacks_in_flight_;
    }
    if (callbacks_in_flight_ == 0) {
      callback_condition_.notify_all();
    }
  }

  void StartAcceptingCallbacks() {
    std::scoped_lock lock(callback_mutex_);
    callbacks_accepting_.store(true);
  }

  void StopAcceptingCallbacks() {
    std::scoped_lock lock(callback_mutex_);
    callbacks_accepting_.store(false);
  }

  void UnregisterCaptureCallbacks() {
    if (frame_callback_registered_ && frame_pool_ != nullptr) {
      try {
        frame_pool_.FrameArrived(frame_token_);
      } catch (const winrt::hresult_error&) {
      }
      frame_callback_registered_ = false;
    }
    if (closed_callback_registered_ && capture_item_ != nullptr) {
      try {
        capture_item_.Closed(closed_token_);
      } catch (const winrt::hresult_error&) {
      }
      closed_callback_registered_ = false;
    }
  }

  void WaitForCallbacks() {
    std::unique_lock lock(callback_mutex_);
    callback_condition_.wait(
        lock, [this]() { return callbacks_in_flight_ == 0; });
  }

  void OnCaptureClosed(const GraphicsCaptureItem&,
                       const winrt::Windows::Foundation::IInspectable&) {
    CallbackLease callback(this);
    if (!callback) {
      return;
    }
    SetReason("source-window-closed", false);
    stop_requested_.store(true);
    frame_condition_.notify_all();
  }

  void ResetFrameTextures() {
    for (auto& slot : frame_slots_) {
      slot.view.Reset();
      slot.texture.Reset();
    }
  }

  bool EnsureFrameTextures(const D3D11_TEXTURE2D_DESC& source_desc) {
    if (frame_width_ == source_desc.Width &&
        frame_height_ == source_desc.Height &&
        frame_slots_[0].texture != nullptr && frame_slots_[0].view != nullptr) {
      return true;
    }
    ResetDiagnosticReadback(&source_diagnostic_readback_);
    ResetFrameTextures();
    D3D11_TEXTURE2D_DESC description = source_desc;
    description.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    description.CPUAccessFlags = 0;
    description.Usage = D3D11_USAGE_DEFAULT;
    description.MiscFlags = 0;
    description.ArraySize = 1;
    description.MipLevels = 1;
    description.SampleDesc.Count = 1;
    description.SampleDesc.Quality = 0;
    for (auto& slot : frame_slots_) {
      if (FAILED(device_->CreateTexture2D(&description, nullptr,
                                          slot.texture.GetAddressOf())) ||
          FAILED(device_->CreateShaderResourceView(
              slot.texture.Get(), nullptr, slot.view.GetAddressOf()))) {
        ResetFrameTextures();
        return false;
      }
    }
    frame_width_ = description.Width;
    frame_height_ = description.Height;
    previous_frame_.Reset();
    current_frame_.Reset();
    pending_actual_frame_.Reset();
    previous_frame_generation_ = 0;
    current_frame_generation_ = 0;
    pending_generation_ = 0;
    ++resize_count_;
    {
      std::scoped_lock state_lock(state_mutex_);
      state_.source_width = frame_width_;
      state_.source_height = frame_height_;
      state_.resize_count = resize_count_;
    }
    return true;
  }

  size_t NextWritableFrameTextureIndex() const {
    for (size_t offset = 1; offset <= kTextureRingSize; ++offset) {
      const size_t candidate =
          (frame_texture_index_ + offset) % kTextureRingSize;
      ID3D11Texture2D* texture = frame_slots_[candidate].texture.Get();
      if (texture != current_frame_.Get() &&
          texture != pending_actual_frame_.Get()) {
        return candidate;
      }
    }
    return kTextureRingSize;
  }

  void OnFrameArrived(const Direct3D11CaptureFramePool& sender,
                      const winrt::Windows::Foundation::IInspectable&) {
    CallbackLease callback(this);
    if (!callback || stop_requested_.load()) {
      return;
    }
    Direct3D11CaptureFrame frame{nullptr};
    try {
      frame = sender.TryGetNextFrame();
      if (frame == nullptr) {
        return;
      }
      const auto content_size = frame.ContentSize();
      if (stop_requested_.load() || !callbacks_accepting_.load()) {
        return;
      }
      if (content_size.Width > 0 && content_size.Height > 0 &&
          (content_size.Width != capture_size_.Width ||
           content_size.Height != capture_size_.Height)) {
        capture_size_ = content_size;
        sender.Recreate(winrt_device_,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized, 3,
                        capture_size_);
      }
      const auto access =
          frame.Surface().as<IDirect3DDxgiInterfaceAccess>();
      ComPtr<ID3D11Texture2D> captured_texture;
      winrt::check_hresult(access->GetInterface(
          IID_PPV_ARGS(captured_texture.GetAddressOf())));
      D3D11_TEXTURE2D_DESC source_desc = {};
      captured_texture->GetDesc(&source_desc);

      std::scoped_lock gpu_lock(gpu_mutex_);
      if (stop_requested_.load() || !callbacks_accepting_.load() ||
          frame_pool_ == nullptr || device_ == nullptr || context_ == nullptr) {
        return;
      }
      std::scoped_lock frame_lock(frame_mutex_);
      if (!EnsureFrameTextures(source_desc)) {
        SetReason("failed-to-allocate-capture-textures", false);
        stop_requested_.store(true);
        return;
      }
      const size_t next_index = NextWritableFrameTextureIndex();
      if (next_index == kTextureRingSize) {
        ++dropped_source_frames_;
        std::scoped_lock state_lock(state_mutex_);
        state_.dropped_source_frames = dropped_source_frames_;
        return;
      }
      frame_texture_index_ = next_index;
      context_->CopyResource(frame_slots_[next_index].texture.Get(),
                             captured_texture.Get());
      previous_frame_ = current_frame_;
      previous_frame_generation_ = current_frame_generation_;
      current_frame_ = frame_slots_[next_index].texture;
      ++frame_generation_;
      current_frame_generation_ = frame_generation_;
      ++captured_frames_;
      const auto now = std::chrono::steady_clock::now();
      if (last_capture_time_.time_since_epoch().count() != 0) {
        const double interval = std::chrono::duration<double>(
                                    now - last_capture_time_)
                                    .count();
        if (interval > 0.0001) {
          capture_interval_ema_ = capture_interval_ema_ == 0.0
                                      ? interval
                                      : capture_interval_ema_ * 0.9 +
                                            interval * 0.1;
        }
      }
      last_capture_time_ = now;
      if (captured_frames_ == 1 &&
          start_time_.time_since_epoch().count() != 0) {
        start_to_first_capture_ms_ =
            std::chrono::duration<double, std::milli>(now - start_time_)
                .count();
      }
      Options options;
      {
        std::scoped_lock options_lock(options_mutex_);
        options = options_;
      }
      if (options.evidence_sampling) {
        if (const auto checksum =
                PollDiagnosticReadback(&source_diagnostic_readback_)) {
          if (last_source_checksum_ != 0 && *checksum != last_source_checksum_) {
            ++pixel_change_count_;
          }
          last_source_checksum_ = *checksum;
        }
        if (ShouldSampleEvidence(captured_frames_)) {
          ScheduleDiagnosticReadback(current_frame_.Get(),
                                     &source_diagnostic_readback_);
        }
      } else {
        ResetDiagnosticReadback(&source_diagnostic_readback_);
      }
      {
        std::scoped_lock state_lock(state_mutex_);
        state_.captured_frames = captured_frames_;
        state_.capture_fps =
            capture_interval_ema_ > 0.0 ? 1.0 / capture_interval_ema_ : 0.0;
        state_.start_to_first_capture_ms = start_to_first_capture_ms_;
        state_.source_pixel_checksum = last_source_checksum_;
        state_.pixel_change_count = pixel_change_count_;
      }
      frame_condition_.notify_one();
    } catch (const winrt::hresult_error& exception) {
      SetReason(HResultMessage("Capture frame", exception.code().value),
                false);
      stop_requested_.store(true);
      frame_condition_.notify_all();
    }
  }

  void ResetDiagnosticReadback(DiagnosticReadback* readback) {
    readback->pending = false;
    readback->completion.Reset();
    readback->staging.Reset();
    readback->width = 0;
    readback->height = 0;
    readback->format = DXGI_FORMAT_UNKNOWN;
  }

  bool EnsureDiagnosticReadback(ID3D11Texture2D* texture,
                                DiagnosticReadback* readback) {
    D3D11_TEXTURE2D_DESC description = {};
    texture->GetDesc(&description);
    if (readback->staging != nullptr && readback->completion != nullptr &&
        readback->width == description.Width &&
        readback->height == description.Height &&
        readback->format == description.Format) {
      return true;
    }
    ResetDiagnosticReadback(readback);
    D3D11_TEXTURE2D_DESC staging_desc = description;
    staging_desc.BindFlags = 0;
    staging_desc.MiscFlags = 0;
    staging_desc.Usage = D3D11_USAGE_STAGING;
    staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    staging_desc.ArraySize = 1;
    staging_desc.MipLevels = 1;
    staging_desc.SampleDesc.Count = 1;
    staging_desc.SampleDesc.Quality = 0;
    if (FAILED(device_->CreateTexture2D(&staging_desc, nullptr,
                                        readback->staging.GetAddressOf()))) {
      ResetDiagnosticReadback(readback);
      return false;
    }
    D3D11_QUERY_DESC query_desc = {};
    query_desc.Query = D3D11_QUERY_EVENT;
    if (FAILED(device_->CreateQuery(&query_desc,
                                    readback->completion.GetAddressOf()))) {
      ResetDiagnosticReadback(readback);
      return false;
    }
    readback->width = description.Width;
    readback->height = description.Height;
    readback->format = description.Format;
    return true;
  }

  void ScheduleDiagnosticReadback(ID3D11Texture2D* texture,
                                  DiagnosticReadback* readback) {
    if (texture == nullptr || readback->pending ||
        !EnsureDiagnosticReadback(texture, readback)) {
      return;
    }
    context_->CopyResource(readback->staging.Get(), texture);
    context_->End(readback->completion.Get());
    readback->pending = true;
  }

  std::optional<uint64_t> PollDiagnosticReadback(
      DiagnosticReadback* readback) {
    if (!readback->pending) {
      return std::nullopt;
    }
    BOOL complete = FALSE;
    const HRESULT query_result = context_->GetData(
        readback->completion.Get(), &complete, sizeof(complete),
        D3D11_ASYNC_GETDATA_DONOTFLUSH);
    if (FAILED(query_result)) {
      readback->pending = false;
      return std::nullopt;
    }
    if (query_result == S_FALSE || !complete) {
      return std::nullopt;
    }
    D3D11_MAPPED_SUBRESOURCE mapped = {};
    const HRESULT map_result = context_->Map(
        readback->staging.Get(), 0, D3D11_MAP_READ,
        D3D11_MAP_FLAG_DO_NOT_WAIT, &mapped);
    if (map_result == DXGI_ERROR_WAS_STILL_DRAWING) {
      return std::nullopt;
    }
    if (FAILED(map_result)) {
      readback->pending = false;
      return std::nullopt;
    }
    uint64_t hash = 1469598103934665603ULL;
    const UINT x_step = std::max<UINT>(1, readback->width / 32);
    const UINT y_step = std::max<UINT>(1, readback->height / 32);
    for (UINT y = 0; y < readback->height; y += y_step) {
      const auto* row = static_cast<const uint8_t*>(mapped.pData) +
                        static_cast<size_t>(y) * mapped.RowPitch;
      for (UINT x = 0; x < readback->width; x += x_step) {
        const auto* pixel = row + static_cast<size_t>(x) * 4;
        for (int channel = 0; channel < 4; ++channel) {
          hash ^= pixel[channel];
          hash *= 1099511628211ULL;
        }
      }
    }
    context_->Unmap(readback->staging.Get(), 0);
    readback->pending = false;
    return hash;
  }

  ID3D11ShaderResourceView* FrameViewForTexture(
      ID3D11Texture2D* texture) const {
    for (const auto& slot : frame_slots_) {
      if (slot.texture.Get() == texture) {
        return slot.view.Get();
      }
    }
    return nullptr;
  }

  bool RenderLoop() {
    device_recovery_requested_ = false;
    uint64_t last_handled_generation = 0;
    {
      std::scoped_lock frame_lock(frame_mutex_);
      last_handled_generation =
          current_frame_ != nullptr && frame_generation_ > 0
              ? frame_generation_ - 1
              : frame_generation_;
    }
    auto last_window_check = std::chrono::steady_clock::now();
    while (!stop_requested_.load()) {
      MSG message = {};
      while (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) {
        if (message.message == WM_QUIT) {
          stop_requested_.store(true);
          break;
        }
        TranslateMessage(&message);
        DispatchMessageW(&message);
      }
      if (stop_requested_.load()) {
        break;
      }
      const auto now = std::chrono::steady_clock::now();
      if (now - last_window_check >= 100ms) {
        last_window_check = now;
        if (!UpdateVisibilityAndBounds()) {
          if (device_recovery_requested_) {
            return true;
          }
          std::unique_lock wait_lock(frame_wait_mutex_);
          frame_condition_.wait_for(wait_lock, 8ms);
          continue;
        }
      }

      ComPtr<ID3D11Texture2D> previous;
      ComPtr<ID3D11Texture2D> current;
      bool synthetic = false;
      uint64_t generation = 0;
      uint64_t previous_generation = 0;
      Options options;
      {
        std::scoped_lock options_lock(options_mutex_);
        options = options_;
      }
      {
        std::scoped_lock gpu_lock(gpu_mutex_);
        std::scoped_lock frame_lock(frame_mutex_);
        if (pending_actual_frame_ != nullptr) {
          previous = pending_actual_frame_;
          current = pending_actual_frame_;
          generation = pending_generation_;
          previous_generation = pending_generation_;
          pending_actual_frame_.Reset();
          pending_generation_ = 0;
        } else if (frame_generation_ > last_handled_generation &&
                   current_frame_ != nullptr) {
          generation = frame_generation_;
          if (options.frame_interpolation_mode != "off" &&
              previous_frame_ != nullptr &&
              DisplayCanFitSyntheticFrame()) {
            previous = previous_frame_;
            current = current_frame_;
            previous_generation = previous_frame_generation_;
            pending_actual_frame_ = current_frame_;
            pending_generation_ = generation;
            synthetic = true;
          } else {
            previous = current_frame_;
            current = current_frame_;
            previous_generation = current_frame_generation_;
          }
          if (generation > last_handled_generation + 1) {
            dropped_source_frames_ +=
                generation - last_handled_generation - 1;
          }
          last_handled_generation = generation;
        }
        if (current != nullptr) {
          std::string render_error;
          if (!RenderFrame(previous.Get(), current.Get(), previous_generation,
                           generation, synthetic, options, &render_error)) {
            SetReason(render_error, false);
            if (device_recovery_requested_) {
              return true;
            }
            stop_requested_.store(true);
          }
        }
      }
      if (current == nullptr) {
        std::unique_lock wait_lock(frame_wait_mutex_);
        frame_condition_.wait_for(wait_lock, 4ms);
      }
    }
    return false;
  }

  bool DisplayCanFitSyntheticFrame() const {
    double display_hz = 0.0;
    {
      std::scoped_lock lock(state_mutex_);
      display_hz = state_.display_hz;
    }
    const double capture_fps =
        capture_interval_ema_ > 0.0 ? 1.0 / capture_interval_ema_ : 0.0;
    return capture_fps == 0.0 || display_hz >= capture_fps * 1.65;
  }

  bool RenderFrame(ID3D11Texture2D* previous,
                   ID3D11Texture2D* current,
                   uint64_t previous_generation,
                   uint64_t current_generation,
                   bool synthetic,
                   const Options& options,
                   std::string* error) {
    if (previous == nullptr || current == nullptr || swap_chain_ == nullptr ||
        render_target_ == nullptr) {
      return true;
    }
    if (synthetic &&
        (previous == current || previous_generation == 0 ||
         current_generation <= previous_generation)) {
      *error =
          "Synthetic present requires two distinct consecutive real frames";
      return false;
    }
    if ((!synthetic &&
         current_generation <= last_actual_source_generation_) ||
        (synthetic &&
         current_generation <= last_synthetic_to_generation_)) {
      ++duplicate_presents_prevented_;
      std::scoped_lock lock(state_mutex_);
      state_.duplicate_presents_prevented = duplicate_presents_prevented_;
      return true;
    }
    D3D11_TEXTURE2D_DESC texture_desc = {};
    current->GetDesc(&texture_desc);
    ID3D11ShaderResourceView* previous_view = FrameViewForTexture(previous);
    ID3D11ShaderResourceView* current_view = FrameViewForTexture(current);
    if (previous_view == nullptr || current_view == nullptr) {
      *error = "Frame texture is not owned by the shader-resource ring";
      return false;
    }
    HRESULT result = S_OK;
    D3D11_MAPPED_SUBRESOURCE mapped = {};
    result = context_->Map(parameters_.Get(), 0, D3D11_MAP_WRITE_DISCARD, 0,
                           &mapped);
    if (FAILED(result)) {
      *error = HResultMessage("Map graphics parameters", result);
      return false;
    }
    const UINT output_width =
        std::max<LONG>(1, output_bounds_.right - output_bounds_.left);
    const UINT output_height =
        std::max<LONG>(1, output_bounds_.bottom - output_bounds_.top);
    const auto interpolation_mode =
        synthetic ? ShaderInterpolationMode(options.frame_interpolation_mode)
                  : InterpolationShaderMode::kOff;
    const bool uses_sharpness =
        options.upscale_mode == "sharp3x3" ||
        options.upscale_mode == "edge-adaptive";
    ShaderParameters shader_parameters = {
        {1.0f / std::max<UINT>(1, texture_desc.Width),
         1.0f / std::max<UINT>(1, texture_desc.Height)},
        {1.0f / output_width, 1.0f / output_height},
        uses_sharpness ? options.sharpness : 0.0f,
        static_cast<uint32_t>(ShaderUpscaleMode(options.upscale_mode)),
        static_cast<uint32_t>(interpolation_mode),
        synthetic ? 0.5f : 1.0f};
    std::memcpy(mapped.pData, &shader_parameters, sizeof(shader_parameters));
    context_->Unmap(parameters_.Get(), 0);

    const float clear_color[4] = {0.0f, 0.0f, 0.0f, 1.0f};
    context_->ClearRenderTargetView(render_target_.Get(), clear_color);
    ID3D11RenderTargetView* render_targets[] = {render_target_.Get()};
    context_->OMSetRenderTargets(1, render_targets, nullptr);
    D3D11_VIEWPORT viewport = {};
    viewport.Width = static_cast<float>(output_width);
    viewport.Height = static_cast<float>(output_height);
    viewport.MaxDepth = 1.0f;
    context_->RSSetViewports(1, &viewport);
    context_->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context_->VSSetShader(vertex_shader_.Get(), nullptr, 0);
    context_->PSSetShader(pixel_shader_.Get(), nullptr, 0);
    ID3D11ShaderResourceView* views[] = {previous_view, current_view};
    context_->PSSetShaderResources(0, 2, views);
    ID3D11SamplerState* sampler = options.upscale_mode == "nearest"
                                     ? point_sampler_.Get()
                                     : linear_sampler_.Get();
    context_->PSSetSamplers(0, 1, &sampler);
    ID3D11Buffer* constant_buffers[] = {parameters_.Get()};
    context_->PSSetConstantBuffers(0, 1, constant_buffers);
    context_->Draw(3, 0);
    ID3D11ShaderResourceView* empty_views[] = {nullptr, nullptr};
    context_->PSSetShaderResources(0, 2, empty_views);

    if (options.evidence_sampling) {
      if (const auto checksum =
              PollDiagnosticReadback(&output_diagnostic_readback_)) {
        if (last_output_checksum_ != 0 &&
            *checksum != last_output_checksum_) {
          ++pixel_change_count_;
        }
        last_output_checksum_ = *checksum;
      }
      if (ShouldSampleEvidence(presented_frames_ + 1)) {
        ComPtr<ID3D11Texture2D> back_buffer;
        if (SUCCEEDED(swap_chain_->GetBuffer(
                0, IID_PPV_ARGS(back_buffer.GetAddressOf())))) {
          ScheduleDiagnosticReadback(back_buffer.Get(),
                                     &output_diagnostic_readback_);
        }
      }
    } else {
      ResetDiagnosticReadback(&output_diagnostic_readback_);
    }
    const auto before_present = std::chrono::steady_clock::now();
    result = swap_chain_->Present(1, 0);
    const auto after_present = std::chrono::steady_clock::now();
    if (result == DXGI_ERROR_DEVICE_REMOVED ||
        result == DXGI_ERROR_DEVICE_RESET) {
      ++device_loss_count_;
      {
        std::scoped_lock lock(state_mutex_);
        state_.device_loss_count = device_loss_count_;
      }
      last_device_loss_reason_ =
          HResultMessage("D3D11 device lost while presenting", result);
      device_recovery_requested_ = true;
      *error = last_device_loss_reason_;
      return false;
    }
    if (FAILED(result)) {
      *error = HResultMessage("Present enhanced game frame", result);
      return false;
    }
    ++presented_frames_;
    if (synthetic) {
      ++synthetic_presented_frames_;
      last_synthetic_from_generation_ = previous_generation;
      last_synthetic_to_generation_ = current_generation;
    } else {
      ++actual_presented_frames_;
      last_actual_source_generation_ = current_generation;
    }
    const double present_ms =
        std::chrono::duration<double, std::milli>(after_present - before_present)
            .count();
    if (presented_frames_ == 1 &&
        start_time_.time_since_epoch().count() != 0) {
      start_to_first_present_ms_ =
          std::chrono::duration<double, std::milli>(after_present - start_time_)
              .count();
    }
    average_present_ms_ = average_present_ms_ == 0.0
                              ? present_ms
                              : average_present_ms_ * 0.95 + present_ms * 0.05;
    if (last_present_time_.time_since_epoch().count() != 0) {
      const double interval =
          std::chrono::duration<double>(after_present - last_present_time_)
              .count();
      if (interval > 0.0001) {
        present_interval_ema_ = present_interval_ema_ == 0.0
                                    ? interval
                                    : present_interval_ema_ * 0.95 +
                                          interval * 0.05;
      }
    }
    last_present_time_ = after_present;
    if (!output_visible_) {
      SetWindowPos(output_window_, HWND_TOPMOST, output_bounds_.left,
                   output_bounds_.top,
                   output_bounds_.right - output_bounds_.left,
                   output_bounds_.bottom - output_bounds_.top,
                   SWP_NOACTIVATE | SWP_SHOWWINDOW);
      if (overlay_window_ != nullptr && IsWindow(overlay_window_)) {
        SetWindowPos(overlay_window_, HWND_TOPMOST, 0, 0, 0, 0,
                     SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
      }
      output_visible_ = true;
    }
    {
      std::scoped_lock lock(state_mutex_);
      state_.actual_presented_frames = actual_presented_frames_;
      state_.synthetic_presented_frames = synthetic_presented_frames_;
      state_.duplicate_presents_prevented = duplicate_presents_prevented_;
      state_.dropped_source_frames = dropped_source_frames_;
      state_.last_actual_source_generation =
          last_actual_source_generation_;
      state_.last_synthetic_from_generation =
          last_synthetic_from_generation_;
      state_.last_synthetic_to_generation = last_synthetic_to_generation_;
      state_.upscale_active =
          options.upscale_mode != "off" &&
          (options.upscale_mode == "sharp3x3" ||
           options.upscale_mode == "edge-adaptive" ||
           options.upscale_mode == "lanczos2" ||
           texture_desc.Width != state_.output_width ||
           texture_desc.Height != state_.output_height);
      if (synthetic) {
        state_.frame_interpolation_active = true;
      }
      state_.average_present_ms = average_present_ms_;
      state_.start_to_first_present_ms = start_to_first_present_ms_;
      state_.present_fps =
          present_interval_ema_ > 0.0 ? 1.0 / present_interval_ema_ : 0.0;
      state_.output_pixel_checksum = last_output_checksum_;
      state_.pixel_change_count = pixel_change_count_;
    }
    return true;
  }

  bool UpdateVisibilityAndBounds() {
    const bool source_usable = IsWindow(source_window_) &&
                               IsWindowVisible(source_window_) &&
                               !IsIconic(source_window_);
    const bool foreground_related =
        source_usable && IsRelatedForeground(source_window_, overlay_window_,
                                             process_tree_);
    if (!source_usable || !foreground_related) {
      if (output_visible_) {
        ShowWindow(output_window_, SW_HIDE);
        output_visible_ = false;
        ++background_pause_count_;
        std::scoped_lock state_lock(state_mutex_);
        state_.background_pause_count = background_pause_count_;
        state_.active = false;
        state_.upscale_active = false;
        state_.frame_interpolation_active = false;
        state_.reason = source_usable ? "background-paused"
                                      : "source-window-unavailable";
      }
      std::scoped_lock frame_lock(frame_mutex_);
      previous_frame_.Reset();
      current_frame_.Reset();
      pending_actual_frame_.Reset();
      previous_frame_generation_ = 0;
      current_frame_generation_ = 0;
      pending_generation_ = 0;
      return false;
    }
    {
      std::scoped_lock state_lock(state_mutex_);
      state_.active = true;
      state_.reason = "active";
    }
    MONITORINFO monitor = {};
    monitor.cbSize = sizeof(monitor);
    if (!GetMonitorInfoW(
            MonitorFromWindow(source_window_, MONITOR_DEFAULTTONEAREST),
            &monitor)) {
      return true;
    }
    if (!EqualRect(&monitor.rcMonitor, &output_bounds_)) {
      output_bounds_ = monitor.rcMonitor;
      std::scoped_lock gpu_lock(gpu_mutex_);
      ResetDiagnosticReadback(&output_diagnostic_readback_);
      render_target_.Reset();
      context_->OMSetRenderTargets(0, nullptr, nullptr);
      const HRESULT result = swap_chain_->ResizeBuffers(
          0, output_bounds_.right - output_bounds_.left,
          output_bounds_.bottom - output_bounds_.top,
          DXGI_FORMAT_UNKNOWN, 0);
      std::string error;
      if (result == DXGI_ERROR_DEVICE_REMOVED ||
          result == DXGI_ERROR_DEVICE_RESET) {
        ++device_loss_count_;
        {
          std::scoped_lock state_lock(state_mutex_);
          state_.device_loss_count = device_loss_count_;
        }
        last_device_loss_reason_ =
            HResultMessage("D3D11 device lost while resizing output", result);
        device_recovery_requested_ = true;
        SetReason(last_device_loss_reason_, false);
        return false;
      }
      if (FAILED(result) || !CreateRenderTarget(&error)) {
        SetReason(FAILED(result) ? HResultMessage("Resize output swap chain",
                                                 result)
                                 : error,
                  false);
        stop_requested_.store(true);
        return false;
      }
      SetWindowPos(output_window_, HWND_TOPMOST, output_bounds_.left,
                   output_bounds_.top,
                   output_bounds_.right - output_bounds_.left,
                   output_bounds_.bottom - output_bounds_.top,
                   SWP_NOACTIVATE | (output_visible_ ? SWP_SHOWWINDOW : 0));
      ++resize_count_;
      std::scoped_lock state_lock(state_mutex_);
      state_.output_width = output_bounds_.right - output_bounds_.left;
      state_.output_height = output_bounds_.bottom - output_bounds_.top;
      state_.display_hz = MonitorRefreshRate(source_window_);
      state_.resize_count = resize_count_;
    }
    return true;
  }

  bool RecoverFromDeviceLoss(std::string* error) {
    if (device_recovery_attempts_ >= kMaxDeviceRecoveryAttempts) {
      *error = "device-recovery-exhausted: " + last_device_loss_reason_;
      return false;
    }
    ++device_recovery_attempts_;
    try {
      SetReason("recovering-device-loss", false);
      StopAcceptingCallbacks();
      UnregisterCaptureCallbacks();
      WaitForCallbacks();
      ReleasePipelineResources();
      if (stop_requested_.load()) {
        *error = "stopped";
        return false;
      }
      std::string rebuild_error;
      if (InitializePipelineResources(&rebuild_error)) {
        return true;
      }
      *error = "device-recovery-failed: " + last_device_loss_reason_ +
               "; rebuild: " + rebuild_error;
      return false;
    } catch (const winrt::hresult_error& exception) {
      *error = "device-recovery-failed: " + last_device_loss_reason_ +
               "; rebuild: " +
               HResultMessage("Rebuild graphics pipeline",
                              exception.code().value);
      return false;
    } catch (const std::exception& exception) {
      *error = "device-recovery-failed: " + last_device_loss_reason_ +
               "; rebuild: " + exception.what();
      return false;
    }
  }

  void ReleasePipelineResources() {
    if (capture_session_ != nullptr) {
      try {
        capture_session_.Close();
      } catch (const winrt::hresult_error&) {
      }
      capture_session_ = nullptr;
    }
    if (frame_pool_ != nullptr) {
      try {
        frame_pool_.Close();
      } catch (const winrt::hresult_error&) {
      }
      frame_pool_ = nullptr;
    }
    capture_item_ = nullptr;
    {
      std::scoped_lock gpu_lock(gpu_mutex_);
      std::scoped_lock frame_lock(frame_mutex_);
      previous_frame_.Reset();
      current_frame_.Reset();
      pending_actual_frame_.Reset();
      previous_frame_generation_ = 0;
      current_frame_generation_ = 0;
      pending_generation_ = 0;
      ResetDiagnosticReadback(&source_diagnostic_readback_);
      ResetDiagnosticReadback(&output_diagnostic_readback_);
      ResetFrameTextures();
      render_target_.Reset();
      swap_chain_.Reset();
      parameters_.Reset();
      point_sampler_.Reset();
      linear_sampler_.Reset();
      pixel_shader_.Reset();
      vertex_shader_.Reset();
      context_.Reset();
      device_.Reset();
    }
    winrt_device_ = nullptr;
    if (output_window_ != nullptr && IsWindow(output_window_)) {
      DestroyWindow(output_window_);
    }
    output_window_ = nullptr;
    output_visible_ = false;
    {
      std::scoped_lock state_lock(state_mutex_);
      state_.output_window = 0;
      state_.active = false;
      state_.upscale_active = false;
      state_.frame_interpolation_active = false;
    }
  }

  void Cleanup() {
    stop_requested_.store(true);
    StopAcceptingCallbacks();
    UnregisterCaptureCallbacks();
    WaitForCallbacks();
    ReleasePipelineResources();
  }

  void Finish(const std::string& reason) {
    std::scoped_lock lock(state_mutex_);
    state_.running = false;
    state_.active = false;
    state_.upscale_active = false;
    state_.frame_interpolation_active = false;
    state_.reason = reason;
    state_.output_window = 0;
  }

  HWND overlay_window_ = nullptr;
  HWND source_window_ = nullptr;
  HWND output_window_ = nullptr;
  RECT output_bounds_ = {};
  bool output_visible_ = false;
  std::unordered_set<DWORD> process_tree_;

  mutable std::mutex state_mutex_;
  mutable std::mutex options_mutex_;
  std::mutex frame_mutex_;
  std::mutex gpu_mutex_;
  std::mutex frame_wait_mutex_;
  std::mutex callback_mutex_;
  std::condition_variable frame_condition_;
  std::condition_variable callback_condition_;
  State state_;
  Options options_;
  std::atomic<bool> stop_requested_{false};
  std::atomic<bool> callbacks_accepting_{false};
  std::atomic<DWORD> worker_thread_id_{0};
  std::thread worker_;
  size_t callbacks_in_flight_ = 0;
  bool frame_callback_registered_ = false;
  bool closed_callback_registered_ = false;
  bool device_recovery_requested_ = false;
  uint32_t device_recovery_attempts_ = 0;
  std::string last_device_loss_reason_;

  ComPtr<ID3D11Device> device_;
  ComPtr<ID3D11DeviceContext> context_;
  IDirect3DDevice winrt_device_{nullptr};
  ComPtr<IDXGISwapChain1> swap_chain_;
  ComPtr<ID3D11RenderTargetView> render_target_;
  ComPtr<ID3D11VertexShader> vertex_shader_;
  ComPtr<ID3D11PixelShader> pixel_shader_;
  ComPtr<ID3D11Buffer> parameters_;
  ComPtr<ID3D11SamplerState> linear_sampler_;
  ComPtr<ID3D11SamplerState> point_sampler_;

  GraphicsCaptureItem capture_item_{nullptr};
  GraphicsCaptureSession capture_session_{nullptr};
  Direct3D11CaptureFramePool frame_pool_{nullptr};
  winrt::event_token frame_token_{};
  winrt::event_token closed_token_{};
  winrt::Windows::Graphics::SizeInt32 capture_size_{};

  std::array<FrameTextureSlot, kTextureRingSize> frame_slots_;
  DiagnosticReadback source_diagnostic_readback_;
  DiagnosticReadback output_diagnostic_readback_;
  size_t frame_texture_index_ = 0;
  uint32_t frame_width_ = 0;
  uint32_t frame_height_ = 0;
  ComPtr<ID3D11Texture2D> previous_frame_;
  ComPtr<ID3D11Texture2D> current_frame_;
  ComPtr<ID3D11Texture2D> pending_actual_frame_;
  uint64_t frame_generation_ = 0;
  uint64_t previous_frame_generation_ = 0;
  uint64_t current_frame_generation_ = 0;
  uint64_t pending_generation_ = 0;
  uint64_t captured_frames_ = 0;
  uint64_t presented_frames_ = 0;
  uint64_t actual_presented_frames_ = 0;
  uint64_t synthetic_presented_frames_ = 0;
  uint64_t duplicate_presents_prevented_ = 0;
  uint64_t dropped_source_frames_ = 0;
  uint64_t last_actual_source_generation_ = 0;
  uint64_t last_synthetic_from_generation_ = 0;
  uint64_t last_synthetic_to_generation_ = 0;
  uint64_t resize_count_ = 0;
  uint64_t background_pause_count_ = 0;
  uint64_t device_loss_count_ = 0;
  uint64_t last_source_checksum_ = 0;
  uint64_t last_output_checksum_ = 0;
  uint64_t pixel_change_count_ = 0;
  double capture_interval_ema_ = 0.0;
  double present_interval_ema_ = 0.0;
  double average_present_ms_ = 0.0;
  double start_to_first_capture_ms_ = 0.0;
  double start_to_first_present_ms_ = 0.0;
  std::chrono::steady_clock::time_point start_time_{};
  std::chrono::steady_clock::time_point last_capture_time_{};
  std::chrono::steady_clock::time_point last_present_time_{};
};

std::unique_ptr<Pipeline> g_pipeline;

std::optional<std::string> ArgumentValue(
    const std::vector<std::string>& arguments,
    const char* key) {
  for (size_t index = 0; index + 1 < arguments.size(); ++index) {
    if (arguments[index] == key) {
      return arguments[index + 1];
    }
  }
  return std::nullopt;
}

}  // namespace

bool QueryCapability(State* state, std::string* error) {
  if (state == nullptr || error == nullptr) {
    return false;
  }
  *state = State{};
  state->backend = kBackendName;
  state->input_passthrough = true;
  try {
    if (!GraphicsCaptureSession::IsSupported()) {
      state->reason = "windows-graphics-capture-not-supported";
      return true;
    }
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    HRESULT result = CreateHardwareDevice(&device, &context);
    if (FAILED(result)) {
      state->reason = HResultMessage("Create hardware D3D11 device", result);
      return true;
    }
    ComPtr<ID3DBlob> vertex_bytecode;
    ComPtr<ID3DBlob> pixel_bytecode;
    std::string shader_error;
    if (!CompileShader("VertexMain", "vs_4_0", &vertex_bytecode,
                       &shader_error) ||
        !CompileShader("PixelMain", "ps_4_0", &pixel_bytecode,
                       &shader_error)) {
      state->reason = shader_error;
      return true;
    }
    ComPtr<ID3D11VertexShader> vertex_shader;
    ComPtr<ID3D11PixelShader> pixel_shader;
    result = device->CreateVertexShader(
        vertex_bytecode->GetBufferPointer(), vertex_bytecode->GetBufferSize(),
        nullptr, vertex_shader.GetAddressOf());
    if (SUCCEEDED(result)) {
      result = device->CreatePixelShader(
          pixel_bytecode->GetBufferPointer(), pixel_bytecode->GetBufferSize(),
          nullptr, pixel_shader.GetAddressOf());
    }
    if (FAILED(result)) {
      state->reason = HResultMessage("Create graphics pipeline shaders", result);
      return true;
    }
    state->supported = true;
    state->upscale_capable = true;
    state->frame_interpolation_capable = true;
    state->reason = "supported";
    return true;
  } catch (const winrt::hresult_error& exception) {
    *error = HResultMessage("Query Windows Graphics Capture",
                            exception.code().value);
    return false;
  }
}

bool Start(HWND overlay_window,
           const Options& requested_options,
           State* state,
           std::string* error) {
  if (state == nullptr || error == nullptr) {
    return false;
  }
  Options options = requested_options;
  options.upscale_mode = NormalizeUpscaleMode(options.upscale_mode);
  options.frame_interpolation_mode =
      NormalizeInterpolationMode(options.frame_interpolation_mode);
  options.sharpness = std::clamp(options.sharpness, 0.0f, 1.0f);
  if (!EnhancementEnabled(options)) {
    Stop();
    QueryCapability(state, error);
    state->reason = "disabled";
    return true;
  }
  if (options.process_id == 0 &&
      (options.source_window == nullptr || !IsWindow(options.source_window))) {
    *error = "A live game process or source window is required";
    return false;
  }
  State capability;
  if (!QueryCapability(&capability, error)) {
    return false;
  }
  if (!capability.supported) {
    *state = capability;
    return true;
  }
  std::scoped_lock lock(g_pipeline_mutex);
  if (g_pipeline != nullptr) {
    g_pipeline->Stop();
    g_pipeline.reset();
  }
  g_pipeline = std::make_unique<Pipeline>(overlay_window, options);
  if (!g_pipeline->Start(error)) {
    g_pipeline.reset();
    return false;
  }
  *state = g_pipeline->GetState();
  return true;
}

bool Configure(const Options& requested_options,
               State* state,
               std::string* error) {
  if (state == nullptr || error == nullptr) {
    return false;
  }
  Options options = requested_options;
  options.upscale_mode = NormalizeUpscaleMode(options.upscale_mode);
  options.frame_interpolation_mode =
      NormalizeInterpolationMode(options.frame_interpolation_mode);
  options.sharpness = std::clamp(options.sharpness, 0.0f, 1.0f);
  if (!EnhancementEnabled(options)) {
    Stop();
    if (!QueryCapability(state, error)) {
      return false;
    }
    state->reason = "disabled";
    return true;
  }
  std::scoped_lock lock(g_pipeline_mutex);
  if (g_pipeline == nullptr) {
    *error = "The graphics pipeline is not running; call start first";
    return false;
  }
  g_pipeline->Configure(options);
  *state = g_pipeline->GetState();
  return true;
}

void Stop() {
  std::unique_ptr<Pipeline> pipeline;
  {
    std::scoped_lock lock(g_pipeline_mutex);
    pipeline = std::move(g_pipeline);
  }
  if (pipeline != nullptr) {
    pipeline->Stop();
  }
}

State GetState() {
  std::scoped_lock lock(g_pipeline_mutex);
  if (g_pipeline != nullptr) {
    return g_pipeline->GetState();
  }
  State state;
  std::string error;
  QueryCapability(&state, &error);
  if (!error.empty()) {
    state.reason = error;
  } else if (state.reason == "supported") {
    state.reason = "stopped";
  }
  return state;
}

Options OptionsFromArguments(const std::vector<std::string>& arguments) {
  Options options;
  if (const auto value = ArgumentValue(arguments, "--overlay-process-id")) {
    try {
      options.process_id = static_cast<DWORD>(std::stoul(*value));
    } catch (const std::exception&) {
      options.process_id = 0;
    }
  }
  options.upscale_mode = NormalizeUpscaleMode(
      ArgumentValue(arguments, "--overlay-upscale-mode").value_or("off"));
  options.frame_interpolation_mode = NormalizeInterpolationMode(
      ArgumentValue(arguments, "--overlay-frame-interpolation-mode")
          .value_or("off"));
  if (const auto value =
          ArgumentValue(arguments, "--overlay-upscale-sharpness")) {
    try {
      options.sharpness = std::clamp(std::stof(*value), 0.0f, 1.0f);
    } catch (const std::exception&) {
      options.sharpness = 0.45f;
    }
  }
  options.evidence_sampling =
      ArgumentValue(arguments, "--overlay-graphics-evidence-sampling")
          .value_or("0") == "1";
  return options;
}

}  // namespace runtime_graphics_pipeline
