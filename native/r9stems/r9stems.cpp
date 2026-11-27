// r9stems — a thin C ABI around a TorchScript source-separation model.
//
// The app loads this library at runtime (dlopen / LoadLibrary) from the
// downloaded "stems" optional feature, so the app binary never links libtorch.
// All signal processing (normalisation, chunking, overlap-add, residuals)
// happens in Rust; this file only runs the network on one segment.

#include <torch/script.h>
#include <torch/torch.h>

#include <cstring>
#include <memory>
#include <sstream>
#include <string>

#if defined(_WIN32)
#define R9S_API extern "C" __declspec(dllexport)
#else
#define R9S_API extern "C" __attribute__((visibility("default")))
#endif

namespace {
constexpr int kVersion = 1;
constexpr int kSources = 4;

thread_local std::string g_error;

struct Context {
  torch::jit::script::Module module;
  torch::Device device{torch::kCPU};
  bool loaded = false;
};

int fail(const std::string& message) {
  g_error = message;
  return -1;
}
}  // namespace

R9S_API int r9s_version() { return kVersion; }

R9S_API const char* r9s_last_error() { return g_error.c_str(); }

// threads <= 0 keeps libtorch's default. use_cuda only takes effect when a
// CUDA device is present (Windows/Linux builds with CUDA).
R9S_API void* r9s_create(int threads, int use_cuda) {
  try {
    auto* ctx = new Context();
    if (threads > 0) {
      at::set_num_threads(threads);
    }
    if (use_cuda && torch::cuda::is_available()) {
      ctx->device = torch::Device(torch::kCUDA, 0);
    }
    return ctx;
  } catch (const std::exception& e) {
    fail(e.what());
    return nullptr;
  }
}

R9S_API void r9s_destroy(void* handle) { delete static_cast<Context*>(handle); }

// 1 when the model runs on a GPU, 0 on CPU.
R9S_API int r9s_uses_gpu(void* handle) {
  auto* ctx = static_cast<Context*>(handle);
  return ctx && ctx->device.is_cuda() ? 1 : 0;
}

R9S_API int r9s_load(void* handle, const char* path_utf8) {
  auto* ctx = static_cast<Context*>(handle);
  if (!ctx || !path_utf8) return fail("invalid arguments");
  try {
    ctx->module = torch::jit::load(std::string(path_utf8), ctx->device);
    ctx->module.eval();
    ctx->loaded = true;
    return 0;
  } catch (const std::exception& e) {
    return fail(std::string("cannot load model: ") + e.what());
  }
}

// Load from an in-memory TorchScript archive. Preferred: avoids narrow-path
// issues on Windows (non-ASCII user folders) — the app reads the file itself.
R9S_API int r9s_load_memory(void* handle, const char* data, long long size) {
  auto* ctx = static_cast<Context*>(handle);
  if (!ctx || !data || size <= 0) return fail("invalid arguments");
  try {
    std::istringstream stream(std::string(data, static_cast<size_t>(size)));
    ctx->module = torch::jit::load(stream, ctx->device);
    ctx->module.eval();
    ctx->loaded = true;
    return 0;
  } catch (const std::exception& e) {
    return fail(std::string("cannot load model: ") + e.what());
  }
}

// input:  planar stereo float32 [2][frames]
// output: float32 [4][2][frames] (drums, bass, other, vocals)
R9S_API int r9s_forward(void* handle, const float* input, int frames, float* output) {
  auto* ctx = static_cast<Context*>(handle);
  if (!ctx || !ctx->loaded) return fail("model not loaded");
  if (!input || !output || frames <= 0) return fail("invalid arguments");
  try {
    torch::NoGradGuard no_grad;
    auto x = torch::from_blob(const_cast<float*>(input), {1, 2, frames}, torch::kFloat32)
                 .to(ctx->device);
    auto y = ctx->module.forward({x}).toTensor();
    y = y.to(torch::kCPU, torch::kFloat32).contiguous();
    if (y.dim() != 4 || y.size(0) != 1 || y.size(1) != kSources || y.size(2) != 2 ||
        y.size(3) != frames) {
      return fail("unexpected model output shape");
    }
    std::memcpy(output, y.data_ptr<float>(), sizeof(float) * kSources * 2 * frames);
    return 0;
  } catch (const std::exception& e) {
    return fail(std::string("inference failed: ") + e.what());
  }
}
