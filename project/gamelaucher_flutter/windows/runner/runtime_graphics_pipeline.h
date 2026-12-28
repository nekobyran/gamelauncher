#ifndef RUNNER_RUNTIME_GRAPHICS_PIPELINE_H_
#define RUNNER_RUNTIME_GRAPHICS_PIPELINE_H_

#include <windows.h>

#include <cstdint>
#include <string>
#include <vector>

namespace runtime_graphics_pipeline {

struct Options {
  DWORD process_id = 0;
  HWND source_window = nullptr;
  std::string upscale_mode = "off";
  std::string frame_interpolation_mode = "off";
  float sharpness = 0.45f;
  bool evidence_sampling = false;
};

struct State {
  bool supported = false;
  bool upscale_capable = false;
  bool frame_interpolation_capable = false;
  bool running = false;
  bool active = false;
  bool upscale_active = false;
  bool frame_interpolation_active = false;
  bool input_passthrough = true;
  std::string backend = "windows-graphics-capture-d3d11";
  std::string requested_upscale_mode = "off";
  std::string requested_frame_interpolation_mode = "off";
  std::string upscale_algorithm = "off";
  std::string frame_interpolation_algorithm = "off";
  std::string reason;
  DWORD process_id = 0;
  uint64_t source_window = 0;
  uint64_t output_window = 0;
  uint32_t source_width = 0;
  uint32_t source_height = 0;
  uint32_t output_width = 0;
  uint32_t output_height = 0;
  double display_hz = 0.0;
  double capture_fps = 0.0;
  double present_fps = 0.0;
  double average_present_ms = 0.0;
  double start_to_first_capture_ms = 0.0;
  double start_to_first_present_ms = 0.0;
  uint64_t captured_frames = 0;
  uint64_t actual_presented_frames = 0;
  uint64_t synthetic_presented_frames = 0;
  uint64_t duplicate_presents_prevented = 0;
  uint64_t dropped_source_frames = 0;
  uint64_t last_actual_source_generation = 0;
  uint64_t last_synthetic_from_generation = 0;
  uint64_t last_synthetic_to_generation = 0;
  uint64_t resize_count = 0;
  uint64_t background_pause_count = 0;
  uint64_t device_loss_count = 0;
  uint64_t source_pixel_checksum = 0;
  uint64_t output_pixel_checksum = 0;
  uint64_t pixel_change_count = 0;
};

// Reports the real OS/API/device capability. It never reports an enabled
// algorithm when Windows Graphics Capture or D3D11 cannot be created.
bool QueryCapability(State* state, std::string* error);

// Starts a single process-wide capture/output pipeline. Repeated Start calls
// replace the previous session only after its worker and GPU resources stop.
bool Start(HWND overlay_window,
           const Options& options,
           State* state,
           std::string* error);

// Applies mode changes without changing the captured window. Passing both
// modes as "off" stops and destroys the output window.
bool Configure(const Options& options, State* state, std::string* error);

void Stop();
State GetState();

// Parses only the implemented runtime-overlay graphics arguments. Upscale
// accepts nearest, bilinear, sharp3x3, edge-adaptive, and lanczos2.
// Interpolation accepts frame-blend, motion-adaptive, and block-motion.
// Unknown and model/driver-branded names fail closed to off.
Options OptionsFromArguments(const std::vector<std::string>& arguments);

}  // namespace runtime_graphics_pipeline

#endif  // RUNNER_RUNTIME_GRAPHICS_PIPELINE_H_
