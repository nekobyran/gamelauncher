// C ABI bridge for the launcher's existing Windows Graphics Capture / D3D11
// upscale and frame-interpolation pipeline. Rust owns the overlay UI and calls
// these flat functions; the pipeline implementation stays in
// gamelaucher_flutter/windows/runner/runtime_graphics_pipeline.cpp so Flutter
// and Rust run the exact same shader and capture code.

#include "runtime_graphics_pipeline.h"

#include <cstddef>
#include <cstring>
#include <string>

extern "C" {

struct MuyGraphicsOptions {
  unsigned int process_id;
  void* source_window;
  const char* upscale_mode;
  const char* frame_interpolation_mode;
  float sharpness;
  int evidence_sampling;
};

struct MuyGraphicsState {
  int supported;
  int upscale_capable;
  int frame_interpolation_capable;
  int running;
  int active;
  int upscale_active;
  int frame_interpolation_active;
  int input_passthrough;
  char backend[96];
  char requested_upscale_mode[96];
  char requested_frame_interpolation_mode[96];
  char upscale_algorithm[96];
  char frame_interpolation_algorithm[96];
  char reason[256];
  unsigned int process_id;
  unsigned int reserved;
  unsigned long long source_window;
  unsigned long long output_window;
  unsigned int source_width;
  unsigned int source_height;
  unsigned int output_width;
  unsigned int output_height;
  double display_hz;
  double capture_fps;
  double present_fps;
  double average_present_ms;
  double start_to_first_capture_ms;
  double start_to_first_present_ms;
  unsigned long long captured_frames;
  unsigned long long actual_presented_frames;
  unsigned long long synthetic_presented_frames;
  unsigned long long duplicate_presents_prevented;
  unsigned long long dropped_source_frames;
  unsigned long long last_actual_source_generation;
  unsigned long long last_synthetic_from_generation;
  unsigned long long last_synthetic_to_generation;
  unsigned long long resize_count;
  unsigned long long background_pause_count;
  unsigned long long device_loss_count;
  unsigned long long source_pixel_checksum;
  unsigned long long output_pixel_checksum;
  unsigned long long pixel_change_count;
};
}

namespace {

void CopyText(char* destination, size_t capacity, const std::string& value) {
  if (destination == nullptr || capacity == 0) {
    return;
  }
  const size_t length =
      value.size() < capacity - 1 ? value.size() : capacity - 1;
  std::memcpy(destination, value.data(), length);
  destination[length] = '\0';
}

void CopyState(const runtime_graphics_pipeline::State& state,
               MuyGraphicsState* output) {
  if (output == nullptr) {
    return;
  }
  std::memset(output, 0, sizeof(*output));
  output->supported = state.supported ? 1 : 0;
  output->upscale_capable = state.upscale_capable ? 1 : 0;
  output->frame_interpolation_capable =
      state.frame_interpolation_capable ? 1 : 0;
  output->running = state.running ? 1 : 0;
  output->active = state.active ? 1 : 0;
  output->upscale_active = state.upscale_active ? 1 : 0;
  output->frame_interpolation_active =
      state.frame_interpolation_active ? 1 : 0;
  output->input_passthrough = state.input_passthrough ? 1 : 0;
  CopyText(output->backend, sizeof(output->backend), state.backend);
  CopyText(output->requested_upscale_mode,
           sizeof(output->requested_upscale_mode),
           state.requested_upscale_mode);
  CopyText(output->requested_frame_interpolation_mode,
           sizeof(output->requested_frame_interpolation_mode),
           state.requested_frame_interpolation_mode);
  CopyText(output->upscale_algorithm, sizeof(output->upscale_algorithm),
           state.upscale_algorithm);
  CopyText(output->frame_interpolation_algorithm,
           sizeof(output->frame_interpolation_algorithm),
           state.frame_interpolation_algorithm);
  CopyText(output->reason, sizeof(output->reason), state.reason);
  output->process_id = state.process_id;
  output->source_window = state.source_window;
  output->output_window = state.output_window;
  output->source_width = state.source_width;
  output->source_height = state.source_height;
  output->output_width = state.output_width;
  output->output_height = state.output_height;
  output->display_hz = state.display_hz;
  output->capture_fps = state.capture_fps;
  output->present_fps = state.present_fps;
  output->average_present_ms = state.average_present_ms;
  output->start_to_first_capture_ms = state.start_to_first_capture_ms;
  output->start_to_first_present_ms = state.start_to_first_present_ms;
  output->captured_frames = state.captured_frames;
  output->actual_presented_frames = state.actual_presented_frames;
  output->synthetic_presented_frames = state.synthetic_presented_frames;
  output->duplicate_presents_prevented = state.duplicate_presents_prevented;
  output->dropped_source_frames = state.dropped_source_frames;
  output->last_actual_source_generation = state.last_actual_source_generation;
  output->last_synthetic_from_generation = state.last_synthetic_from_generation;
  output->last_synthetic_to_generation = state.last_synthetic_to_generation;
  output->resize_count = state.resize_count;
  output->background_pause_count = state.background_pause_count;
  output->device_loss_count = state.device_loss_count;
  output->source_pixel_checksum = state.source_pixel_checksum;
  output->output_pixel_checksum = state.output_pixel_checksum;
  output->pixel_change_count = state.pixel_change_count;
}

runtime_graphics_pipeline::Options ToOptions(const MuyGraphicsOptions* input) {
  runtime_graphics_pipeline::Options options;
  if (input == nullptr) {
    return options;
  }
  options.process_id = static_cast<DWORD>(input->process_id);
  options.source_window = static_cast<HWND>(input->source_window);
  if (input->upscale_mode != nullptr) {
    options.upscale_mode = input->upscale_mode;
  }
  if (input->frame_interpolation_mode != nullptr) {
    options.frame_interpolation_mode = input->frame_interpolation_mode;
  }
  options.sharpness = input->sharpness;
  options.evidence_sampling = input->evidence_sampling != 0;
  return options;
}

void CopyError(char* error, int error_capacity, const std::string& message) {
  if (error != nullptr && error_capacity > 0) {
    CopyText(error, static_cast<size_t>(error_capacity), message);
  }
}

}  // namespace

extern "C" {

int muy_graphics_query_capability(MuyGraphicsState* output, char* error,
                                  int error_capacity) {
  runtime_graphics_pipeline::State state;
  std::string message;
  const bool ok = runtime_graphics_pipeline::QueryCapability(&state, &message);
  CopyState(state, output);
  CopyError(error, error_capacity, message);
  return ok ? 1 : 0;
}

int muy_graphics_start(void* overlay_window, const MuyGraphicsOptions* options,
                       MuyGraphicsState* output, char* error,
                       int error_capacity) {
  runtime_graphics_pipeline::State state;
  std::string message;
  const bool ok = runtime_graphics_pipeline::Start(
      static_cast<HWND>(overlay_window), ToOptions(options), &state, &message);
  CopyState(state, output);
  CopyError(error, error_capacity, message);
  return ok ? 1 : 0;
}

int muy_graphics_configure(const MuyGraphicsOptions* options,
                           MuyGraphicsState* output, char* error,
                           int error_capacity) {
  runtime_graphics_pipeline::State state;
  std::string message;
  const bool ok = runtime_graphics_pipeline::Configure(ToOptions(options),
                                                       &state, &message);
  CopyState(state, output);
  CopyError(error, error_capacity, message);
  return ok ? 1 : 0;
}

void muy_graphics_stop(void) { runtime_graphics_pipeline::Stop(); }

void muy_graphics_get_state(MuyGraphicsState* output) {
  const runtime_graphics_pipeline::State state =
      runtime_graphics_pipeline::GetState();
  CopyState(state, output);
}

}
