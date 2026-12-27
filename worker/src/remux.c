// SPDX-License-Identifier: GPL-3.0-only
// Worker-only adapter. All FFmpeg structures stay on the C side. One
// synchronous owner, one active input and one reusable packet per job.
#include <libavformat/avformat.h>
#include <libavutil/error.h>
#include <libavutil/mem.h>
#include <string.h>

typedef struct {
    AVFormatContext *in, *out;
    AVPacket *packet;
    AVRational rate;
    int video;
    int (*interrupt)(void *);
} Remux;

// Safe after partial initialization as well as a successful finish.
void sc_free(Remux *r) {
    avformat_close_input(&r->in);
    av_packet_free(&r->packet);
    if (r->out) {
        avio_closep(&r->out->pb);
        avformat_free_context(r->out);
    }
    av_free(r);
}

int sc_create(Remux **result, const char *path, const char *muxer,
              int num, int den, int (*interrupt)(void *)) {
    Remux *r = av_mallocz(sizeof(*r));
    if (!r) return AVERROR(ENOMEM);
    *result = r;
    r->packet = av_packet_alloc();
    if (!r->packet) return AVERROR(ENOMEM);
    r->rate.num = num;
    r->rate.den = den;
    int err = avformat_alloc_output_context2(&r->out, NULL, muxer, path);
    if (err < 0) return err;
    r->out->interrupt_callback.callback = interrupt;
    r->interrupt = interrupt;
    r->out->avoid_negative_ts = AVFMT_AVOID_NEG_TS_DISABLED;
    err = avio_open2(&r->out->pb, path, AVIO_FLAG_WRITE,
                     &r->out->interrupt_callback, NULL);
    if (err < 0) return err;
    return (r->out->pb->seekable & AVIO_SEEKABLE_NORMAL) ? 0 : AVERROR(ESPIPE);
}

int sc_tag(Remux *r, const char *key, const char *value) {
    return av_dict_set(&r->out->metadata, key, value, 0);
}

// The first selected stream supplies the decoder configuration. Do not
// inherit source tags, time offsets or non-video tracks.
static int header(Remux *r, AVStream *source) {
    AVStream *stream = avformat_new_stream(r->out, NULL);
    if (!stream) return AVERROR(ENOMEM);
    int err = avcodec_parameters_copy(stream->codecpar, source->codecpar);
    if (err < 0) return err;
    stream->codecpar->codec_tag = 0;
    stream->disposition = AV_DISPOSITION_DEFAULT;
    stream->sample_aspect_ratio = source->sample_aspect_ratio;
    stream->avg_frame_rate = r->rate;
    stream->time_base = AV_TIME_BASE_Q;
    AVDictionary *opts = NULL;
    if (strcmp(r->out->oformat->name, "matroska") != 0) {
        stream->codecpar->codec_tag = stream->codecpar->codec_id == AV_CODEC_ID_HEVC
            ? MKTAG('h','v','c','1') : MKTAG('a','v','c','1');
        err = av_dict_set(&opts, "movie_timescale", "1000000", 0);
        if (err >= 0) err = av_dict_set(&opts, "use_editlist", "1", 0);
        if (err >= 0) err = av_dict_set(&opts, "video_track_timescale",
            strcmp(r->out->oformat->name, "mov") == 0 ? "60000" : "1000000", 0);
    }
    if (err >= 0) err = avformat_write_header(r->out, &opts);
    if (err >= 0 && av_dict_count(opts)) err = AVERROR_OPTION_NOT_FOUND;
    av_dict_free(&opts);
    return err;
}

// Count video packets only, just like the FFprobe index. Seeking by PTS
// could land in another GOP or skip packets with reordered timestamps.
static int next_video(Remux *r) {
    for (;;) {
        if (r->interrupt(NULL)) return AVERROR_EXIT;
        int err = av_read_frame(r->in, r->packet);
        if (err < 0) return err;
        if (r->packet->stream_index == r->video) return 0;
        av_packet_unref(r->packet);
    }
}

int sc_select(Remux *r, const char *path, const char *format, int video, size_t skip) {
    avformat_close_input(&r->in);
    const AVInputFormat *demux = av_find_input_format(format);
    if (!demux) return AVERROR_DEMUXER_NOT_FOUND;
    r->in = avformat_alloc_context();
    if (!r->in) return AVERROR(ENOMEM);
    r->in->interrupt_callback.callback = r->interrupt;
    AVDictionary *opts = NULL;
    int err = av_dict_set(&opts, "protocol_whitelist", "file", 0);
    if (err >= 0) err = avformat_open_input(&r->in, path, demux, &opts);
    av_dict_free(&opts);
    if (err < 0) return err;
    if (video < 0 || (unsigned)video >= r->in->nb_streams ||
        r->in->streams[video]->codecpar->codec_type != AVMEDIA_TYPE_VIDEO)
        return AVERROR_STREAM_NOT_FOUND;
    r->video = video;
    if (!r->out->nb_streams) {
        err = header(r, r->in->streams[video]);
        if (err < 0) return err;
    }
    for (size_t i = 0; i < skip; ++i) {
        err = next_video(r);
        if (err < 0) return err;
        av_packet_unref(r->packet);
    }
    return 0;
}

int sc_packet(Remux *r, int64_t pts, int64_t dts, int64_t duration) {
    int err = next_video(r);
    if (err < 0) return err;
    AVPacket *p = r->packet;
    p->stream_index = 0;
    p->pos = -1;
    p->pts = pts;
    p->dts = dts;
    p->duration = duration;
    // Muxers can change the requested time base when writing the header.
    av_packet_rescale_ts(p, AV_TIME_BASE_Q, r->out->streams[0]->time_base);
    // A single stream needs no interleaving queue. av_write_frame borrows
    // the packet and the caller releases it on both success and failure.
    err = av_write_frame(r->out, p);
    av_packet_unref(p);
    return err;
}

int sc_finish(Remux *r) {
    int err = av_write_trailer(r->out);
    int close_err = avio_closep(&r->out->pb);
    return err < 0 ? err : close_err;
}
