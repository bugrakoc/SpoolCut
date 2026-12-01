/* Observational Linux harness for the released Qt executable. This is
 * enabled only in distinct counter runs. It forwards each libmpv call
 * unchanged and samples properties on the existing render thread. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <math.h>
#include <mpv/client.h>
#include <mpv/render.h>
#include <mpv/render_gl.h>
#include <stdio.h>
#include <time.h>

static mpv_handle *player;
static mpv_render_context *preview;
static double last_sample;

static double read_number(const char *name)
{
    double value;
    return mpv_get_property(player, name, MPV_FORMAT_DOUBLE, &value) < 0 || !isfinite(value)
        ? -1.0 : value;
}

int mpv_render_context_create(mpv_render_context **result, mpv_handle *handle, mpv_render_param *args)
{
    int (*forward)(mpv_render_context **, mpv_handle *, mpv_render_param *) =
        dlsym(RTLD_NEXT, "mpv_render_context_create");
    int status = forward(result, handle, args);
    if (status >= 0) {
        player = handle;
        preview = *result;
        last_sample = 0.0;
    }
    return status;
}

void mpv_render_context_free(mpv_render_context *context)
{
    void (*forward)(mpv_render_context *) = dlsym(RTLD_NEXT, "mpv_render_context_free");
    if (context == preview) {
        preview = NULL;
        player = NULL;
    }
    forward(context);
}

int mpv_render_context_render(mpv_render_context *context, mpv_render_param *args)
{
    int (*forward)(mpv_render_context *, mpv_render_param *) =
        dlsym(RTLD_NEXT, "mpv_render_context_render");
    int status = forward(context, args);
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    double seconds = now.tv_sec + now.tv_nsec / 1e9;
    if (player && context == preview && status >= 0 && seconds - last_sample >= 0.20) {
        last_sample = seconds;
        int width = 0, height = 0;
        for (mpv_render_param *param = args; param->type; param++) {
            if (param->type == MPV_RENDER_PARAM_OPENGL_FBO) {
                const mpv_opengl_fbo *fbo = param->data;
                width = fbo->w;
                height = fbo->h;
            } else if (param->type == MPV_RENDER_PARAM_SW_SIZE) {
                const int *size = param->data;
                width = size[0];
                height = size[1];
            }
        }
        fprintf(stderr,
                "qt_mpv_sample monotonic=%.6f position=%.6f video_drop=%.0f decoder_drop=%.0f avsync=%.6f viewport=%dx%d\n",
                seconds, read_number("time-pos"), read_number("frame-drop-count"),
                read_number("decoder-frame-drop-count"), read_number("avsync"), width, height);
    }
    return status;
}
