// SPDX-License-Identifier: GPL-3.0-only
// Worker-only adapter. All FFmpeg structures stay on the C side. One
// synchronous owner, independent video and AAC cursors and one reusable packet per job.
#include <libavformat/avformat.h>
#include <libavutil/error.h>
#include <libavutil/mem.h>
#include <string.h>

typedef struct {
    AVFormatContext *in, *aac, *out;
    AVPacket *packet;
    AVRational rate;
    uint8_t *record;
    int record_size;
    int video, audio, delayed, pcm_rate, channels;
    int (*interrupt)(void *);
} Remux;

// Safe after partial initialization as well as a successful finish.
void sc_free(Remux *r) {
    avformat_close_input(&r->in);
    avformat_close_input(&r->aac);
    av_freep(&r->record);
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

// Hold the padded decoder record until the first video selection transfers
// ownership to AVCodecParameters. sc_free handles an earlier failure.
int sc_configuration(Remux *r, const uint8_t *record, int size) {
    if (r->out->nb_streams || r->record || size <= 0 ||
        size > INT_MAX - AV_INPUT_BUFFER_PADDING_SIZE) return AVERROR(EINVAL);
    r->record = av_mallocz(size + AV_INPUT_BUFFER_PADDING_SIZE);
    if (!r->record) return AVERROR(ENOMEM);
    memcpy(r->record, record, size);
    r->record_size = size;
    return 0;
}

// avformat_free_context owns each chapter as soon as it enters the array.
int sc_chapter(Remux *r, int64_t start, int64_t end, const char *title) {
    AVFormatContext *out = r->out;
    if (out->nb_streams || start < 0 || end <= start || out->nb_chapters == UINT_MAX)
        return AVERROR(EINVAL);
    AVChapter **list = av_realloc_array(out->chapters, out->nb_chapters + 1, sizeof(*list));
    if (!list) return AVERROR(ENOMEM);
    out->chapters = list;
    AVChapter *chapter = av_mallocz(sizeof(*chapter));
    if (!chapter) return AVERROR(ENOMEM);
    list[out->nb_chapters++] = chapter;
    chapter->id = out->nb_chapters;
    chapter->time_base = (AVRational){1, 1000000000};
    chapter->start = start;
    chapter->end = end;
    return av_dict_set(&chapter->metadata, "title", title, 0);
}

// The first selected stream supplies the decoder configuration. Do not
// inherit source tags, time offsets or unselected tracks.
static int header(Remux *r, AVStream *source) {
    AVStream *stream = avformat_new_stream(r->out, NULL);
    if (!stream) return AVERROR(ENOMEM);
    int err = avcodec_parameters_copy(stream->codecpar, source->codecpar);
    if (err < 0) return err;
    if (r->record) {
        av_freep(&stream->codecpar->extradata);
        stream->codecpar->extradata = r->record;
        stream->codecpar->extradata_size = r->record_size;
        r->record = NULL;
    }
    stream->codecpar->codec_tag = 0;
    stream->disposition = AV_DISPOSITION_DEFAULT;
    stream->sample_aspect_ratio = source->sample_aspect_ratio;
    stream->avg_frame_rate = r->rate;
    stream->time_base = AV_TIME_BASE_Q;
    if (r->aac || r->pcm_rate) {
        AVStream *audio = avformat_new_stream(r->out, NULL);
        if (!audio) return AVERROR(ENOMEM);
        AVCodecParameters *par = audio->codecpar;
        if (r->aac) {
            err = avcodec_parameters_copy(par, r->aac->streams[r->audio]->codecpar);
            if (err < 0) return err;
            par->codec_tag = 0;
            par->frame_size = 1024;
            // Selection already excluded priming and partial frames. Source
            // padding would tell Matroska to discard selected samples again.
            par->initial_padding = par->trailing_padding = 0;
        } else {
            par->codec_type = AVMEDIA_TYPE_AUDIO;
            par->codec_id = AV_CODEC_ID_PCM_S24LE;
            par->sample_rate = r->pcm_rate;
            par->bits_per_coded_sample = par->bits_per_raw_sample = 24;
            par->block_align = 3 * r->channels;
            av_channel_layout_default(&par->ch_layout, r->channels);
        }
        audio->disposition = AV_DISPOSITION_DEFAULT;
        audio->time_base = (AVRational){1, par->sample_rate};
    }
    AVDictionary *opts = NULL;
    if (strcmp(r->out->oformat->name, "matroska") != 0) {
        stream->codecpar->codec_tag = stream->codecpar->codec_id == AV_CODEC_ID_HEVC
            ? MKTAG('h','v','c','1') : MKTAG('a','v','c','1');
        err = av_dict_set(&opts, "movie_timescale", "1000000", 0);
        if (err >= 0) err = av_dict_set(&opts, "use_editlist", "1", 0);
        // A late first AAC frame needs an ISO edit list that exposes its full tail.
        if (err >= 0 && r->delayed)
            err = av_dict_set(&opts, "movflags", "+frag_keyframe+delay_moov+default_base_moof", 0);
        if (err >= 0) err = av_dict_set(&opts, "video_track_timescale",
            strcmp(r->out->oformat->name, "mov") == 0 ? "60000" : "1000000", 0);
    }
    if (err >= 0) err = avformat_write_header(r->out, &opts);
    if (err >= 0 && av_dict_count(opts)) err = AVERROR_OPTION_NOT_FOUND;
    av_dict_free(&opts);
    return err;
}

// Scan by stream ordinal, not PTS. Separate demuxers prevent long gaps
// or reordered pictures from requiring a queue of unselected packets.
static int next_packet(Remux *r, AVFormatContext *input, int index) {
    for (;;) {
        if (r->interrupt(NULL)) return AVERROR_EXIT;
        int err = av_read_frame(input, r->packet);
        if (err < 0) return err;
        if (r->packet->stream_index == index) return 0;
        av_packet_unref(r->packet);
    }
}

int sc_select(Remux *r, const char *path, const char *format, int index,
              size_t skip, int audio, int delayed) {
    AVFormatContext **input = audio ? &r->aac : &r->in;
    avformat_close_input(input);
    const AVInputFormat *demux = av_find_input_format(format);
    if (!demux) return AVERROR_DEMUXER_NOT_FOUND;
    *input = avformat_alloc_context();
    if (!*input) return AVERROR(ENOMEM);
    (*input)->interrupt_callback.callback = r->interrupt;
    AVDictionary *opts = NULL;
    int err = av_dict_set(&opts, "protocol_whitelist", "file", 0);
    if (err >= 0) err = avformat_open_input(input, path, demux, &opts);
    av_dict_free(&opts);
    if (err < 0) return err;
    // Never leave a failed AAC selection addressable by a later header.
    if (index < 0 || (unsigned)index >= (*input)->nb_streams) {
        avformat_close_input(input);
        return AVERROR_STREAM_NOT_FOUND;
    }
    AVStream *stream = (*input)->streams[index];
    if (audio) {
        if (stream->codecpar->codec_id != AV_CODEC_ID_AAC ||
            stream->codecpar->sample_rate <= 0 || r->pcm_rate) {
            avformat_close_input(input);
            return AVERROR_INVALIDDATA;
        }
        r->audio = index;
        r->delayed = delayed;
    } else {
        if (stream->codecpar->codec_type != AVMEDIA_TYPE_VIDEO)
            return AVERROR_STREAM_NOT_FOUND;
        r->video = index;
        if (!r->out->nb_streams) {
            err = header(r, stream);
            if (err < 0) return err;
        }
    }
    for (size_t i = 0; i < skip; ++i) {
        err = next_packet(r, *input, index);
        if (err < 0) return err;
        av_packet_unref(r->packet);
    }
    return 0;
}

int sc_pcm(Remux *r, int rate, int channels) {
    if (r->out->nb_streams || r->aac || rate <= 0 || (channels != 1 && channels != 2))
        return AVERROR(EINVAL);
    r->pcm_rate = rate;
    r->channels = channels;
    return 0;
}

// The caller feeds both streams near decode order. libavformat owns the
// packet reference after submission, including on error, and sorts across
// clip boundaries where the next GOP can start before the prior audio ends.
static int submit(Remux *r, int index, AVRational base, int64_t pts,
                  int64_t dts, int64_t duration) {
    AVPacket *p = r->packet;
    p->stream_index = index;
    p->pos = -1;
    p->pts = pts;
    p->dts = dts;
    p->duration = duration;
    av_packet_rescale_ts(p, base, r->out->streams[index]->time_base);
    return av_interleaved_write_frame(r->out, p);
}

int sc_packet(Remux *r, int64_t pts, int64_t dts, int64_t duration) {
    int err = next_packet(r, r->in, r->video);
    if (err < 0) return err;
    return submit(r, 0, AV_TIME_BASE_Q, pts, dts, duration);
}

// A null payload selects the next complete AAC packet. Copy borrowed PCM
// into a refcounted packet because the muxer can retain it after return.
int sc_audio(Remux *r, int64_t pts, const uint8_t *data, int size) {
    if (r->out->nb_streams != 2) return AVERROR(EINVAL);
    int samples = 1024;
    if (data) {
        if (!r->pcm_rate || size <= 0 || size % (3 * r->channels)) return AVERROR(EINVAL);
        int err = av_new_packet(r->packet, size);
        if (err < 0) return err;
        memcpy(r->packet->data, data, size);
        r->packet->flags = AV_PKT_FLAG_KEY;
        samples = size / (3 * r->channels);
    } else {
        if (!r->aac) return AVERROR(EINVAL);
        int err = next_packet(r, r->aac, r->audio);
        if (err < 0) return err;
    }
    AVRational base = {1, r->out->streams[1]->codecpar->sample_rate};
    return submit(r, 1, base, pts, pts, samples);
}

int sc_finish(Remux *r) {
    int err = av_write_trailer(r->out);
    int close_err = avio_closep(&r->out->pb);
    return err < 0 ? err : close_err;
}
