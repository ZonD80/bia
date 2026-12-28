/* The sound of a phone call for bia, run as root by the app for the time of one call.
 *
 * Android lets no app hear or speak into a call; the sound card does (as on the Mi A2 bia ran
 * on: agent/source/crates/bia-mcp-phone/src/call.rs has the story). Only bia talks and
 * listens: the phone's own microphones and earpiece are at 0 meanwhile.
 *
 *   biacall probe <card> <control>...       exit 0 when the card has all of them
 *   biacall restore <card> <state file>     levels left behind by a killed run
 *   biacall run <card> <capture dev> <playback dev> <state file> <control>=<value>...
 *
 * `run` speaks frames on stdin/stdout, [type u8][length u16 BE][bytes]; sound is 16 kHz mono
 * s16le. In: 0 sound to play, 1 forget what is not played yet, 2 mark (4 bytes), 3 nothing
 * (still there). Out: 0 the caller's sound, 2 a mark whose sound has played, 4 a problem (text).
 * It ends when stdin does, and gives every control its old value back.
 */
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>
#include <sound/asound.h>

#define RATE 16000
#define PREBUFFER (RATE / 5) /* 200 ms: a late piece is one short pause, not a stutter */
#define KEEP (RATE * 600)    /* ten minutes of speech at most */

static volatile int running = 1;

/* ---- controls ---- */

#define MAX_CTL 48
static int ctl = -1;
static struct { char name[44]; long old[2]; unsigned n; } saved[MAX_CTL];
static int nsaved;
static char state_file[512];

static int ctl_open(const char *card) {
    char p[64];
    snprintf(p, sizeof p, "/dev/snd/controlC%s", card);
    ctl = open(p, O_RDWR | O_CLOEXEC);
    return ctl;
}

static void named(struct snd_ctl_elem_id *id, const char *name) {
    id->iface = SNDRV_CTL_ELEM_IFACE_MIXER;
    strncpy((char *)id->name, name, sizeof id->name - 1);
}

static int ctl_info(const char *name, struct snd_ctl_elem_info *i) {
    memset(i, 0, sizeof *i);
    named(&i->id, name);
    return ioctl(ctl, SNDRV_CTL_IOCTL_ELEM_INFO, i);
}

static int ctl_get(const char *name, long v[2], unsigned *n) {
    struct snd_ctl_elem_info i;
    if (ctl_info(name, &i) < 0) return -1;
    struct snd_ctl_elem_value e;
    memset(&e, 0, sizeof e);
    named(&e.id, name);
    if (ioctl(ctl, SNDRV_CTL_IOCTL_ELEM_READ, &e) < 0) return -1;
    *n = i.count > 2 ? 2 : i.count;
    for (unsigned k = 0; k < *n; k++) v[k] = e.value.integer.value[k];
    return 0;
}

static int ctl_set(const char *name, const long v[2], unsigned n) {
    struct snd_ctl_elem_value e;
    memset(&e, 0, sizeof e);
    named(&e.id, name);
    for (unsigned k = 0; k < n; k++) e.value.integer.value[k] = v[k];
    return ioctl(ctl, SNDRV_CTL_IOCTL_ELEM_WRITE, &e) < 0 ? -1 : 0;
}

/* Only calls that are allowed in a signal handler. */
static void restore(void) {
    for (int i = nsaved - 1; i >= 0; i--) ctl_set(saved[i].name, saved[i].old, saved[i].n);
    nsaved = 0;
    if (state_file[0]) unlink(state_file);
}

static void restore_file(const char *file) {
    FILE *f = fopen(file, "r");
    if (!f) return;
    char line[128];
    while (fgets(line, sizeof line, f)) {
        long v[2] = {0, 0};
        unsigned n;
        int at = 0;
        if (sscanf(line, "%u %ld %ld %n", &n, &v[0], &v[1], &at) >= 3 && at && n <= 2) {
            line[strcspn(line, "\n")] = 0;
            ctl_set(line + at, v, n);
        }
    }
    fclose(f);
    unlink(file);
}

static void on_signal(int s) {
    (void)s;
    restore();
    _exit(0);
}

/* ---- frames ---- */

static pthread_mutex_t out_lock = PTHREAD_MUTEX_INITIALIZER;

static int all(int fd, void *b, size_t n, int wr) {
    char *p = b;
    while (n) {
        ssize_t r = wr ? write(fd, p, n) : read(fd, p, n);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return -1;
        p += r;
        n -= (size_t)r;
    }
    return 0;
}

static void emit(uint8_t type, const void *b, size_t n) {
    uint8_t f[3 + 4096];
    if (n > 4096) n = 4096;
    f[0] = type;
    f[1] = (uint8_t)(n >> 8);
    f[2] = (uint8_t)n;
    memcpy(f + 3, b, n);
    pthread_mutex_lock(&out_lock);
    if (all(1, f, n + 3, 1) < 0) running = 0;
    pthread_mutex_unlock(&out_lock);
}

static void problem(const char *what, int err) {
    char t[256];
    int n = snprintf(t, sizeof t, "%s: %s", what, strerror(err));
    emit(4, t, (size_t)n);
}

/* ---- sound devices ---- */

static struct snd_interval *ival(struct snd_pcm_hw_params *p, int n) {
    return &p->intervals[n - SNDRV_PCM_HW_PARAM_FIRST_INTERVAL];
}
static void exact(struct snd_pcm_hw_params *p, int n, unsigned v) {
    ival(p, n)->min = ival(p, n)->max = v;
    ival(p, n)->integer = 1;
}
static void only(struct snd_pcm_hw_params *p, int n, unsigned bit) {
    struct snd_mask *m = &p->masks[n - SNDRV_PCM_HW_PARAM_FIRST_MASK];
    memset(m, 0, sizeof *m);
    m->bits[bit >> 5] = 1u << (bit & 31);
}

typedef struct { int fd; unsigned rate, ch, period, periods; } pcm;

/* The first of the usual shapes the device takes; 0 or -errno. */
static int pcm_open(pcm *d, const char *card, const char *dev, int play) {
    static const unsigned rates[][2] = {{16000, 1}, {48000, 1}, {48000, 2}, {8000, 1}, {16000, 2}};
    static const unsigned ms[] = {20, 30, 60, 0};
    char p[64];
    snprintf(p, sizeof p, "/dev/snd/pcmC%sD%s%c", card, dev, play ? 'p' : 'c');
    int why = EINVAL;
    for (int r = 0; r < 5; r++)
        for (int m = 0; m < 4; m++) {
            int fd = open(p, O_RDWR | O_CLOEXEC);
            if (fd < 0) return -errno;
            struct snd_pcm_hw_params h;
            memset(&h, 0, sizeof h);
            for (int i = SNDRV_PCM_HW_PARAM_FIRST_MASK; i <= SNDRV_PCM_HW_PARAM_LAST_MASK; i++)
                memset(&h.masks[i - SNDRV_PCM_HW_PARAM_FIRST_MASK], 0xff, sizeof(struct snd_mask));
            for (int i = SNDRV_PCM_HW_PARAM_FIRST_INTERVAL; i <= SNDRV_PCM_HW_PARAM_LAST_INTERVAL; i++)
                ival(&h, i)->max = ~0u;
            h.rmask = ~0u;
            h.info = ~0u;
            only(&h, SNDRV_PCM_HW_PARAM_ACCESS, SNDRV_PCM_ACCESS_RW_INTERLEAVED);
            only(&h, SNDRV_PCM_HW_PARAM_FORMAT, SNDRV_PCM_FORMAT_S16_LE);
            only(&h, SNDRV_PCM_HW_PARAM_SUBFORMAT, SNDRV_PCM_SUBFORMAT_STD);
            exact(&h, SNDRV_PCM_HW_PARAM_RATE, rates[r][0]);
            exact(&h, SNDRV_PCM_HW_PARAM_CHANNELS, rates[r][1]);
            if (ms[m]) {
                exact(&h, SNDRV_PCM_HW_PARAM_PERIOD_SIZE, rates[r][0] * ms[m] / 1000);
                exact(&h, SNDRV_PCM_HW_PARAM_PERIODS, 4);
            }
            if (ioctl(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &h) < 0) {
                why = errno;
                close(fd);
                continue;
            }
            d->fd = fd;
            d->rate = rates[r][0];
            d->ch = rates[r][1];
            d->period = ival(&h, SNDRV_PCM_HW_PARAM_PERIOD_SIZE)->min;
            d->periods = ival(&h, SNDRV_PCM_HW_PARAM_PERIODS)->min;
            struct snd_pcm_sw_params s;
            memset(&s, 0, sizeof s);
            s.period_step = 1;
            s.avail_min = d->period;
            s.start_threshold = play ? d->period * (d->periods > 2 ? 2 : 1) : 1;
            s.stop_threshold = (snd_pcm_uframes_t)d->period * d->periods;
            s.boundary = s.stop_threshold;
            while (s.boundary * 2 <= 0x7fffffffUL - s.stop_threshold) s.boundary *= 2;
            if (ioctl(fd, SNDRV_PCM_IOCTL_SW_PARAMS, &s) < 0 || ioctl(fd, SNDRV_PCM_IOCTL_PREPARE) < 0) {
                why = errno;
                close(fd);
                continue;
            }
            return 0;
        }
    return -why;
}

/* The call's audio path comes up a moment after the call does. */
static int pcm_wait(pcm *d, const char *card, const char *dev, int play) {
    int r = -EINVAL;
    for (int i = 0; i < 50 && running; i++) {
        if ((r = pcm_open(d, card, dev, play)) == 0) return 0;
        usleep(100000);
    }
    return r;
}

static int xfer(pcm *d, int16_t *b, unsigned frames, int play) {
    while (frames && running) {
        struct snd_xferi x = {.buf = b, .frames = frames};
        if (ioctl(d->fd, play ? SNDRV_PCM_IOCTL_WRITEI_FRAMES : SNDRV_PCM_IOCTL_READI_FRAMES, &x) < 0) {
            if (errno == EINTR) continue;
            if ((errno == EPIPE || errno == ESTRPIPE) && ioctl(d->fd, SNDRV_PCM_IOCTL_PREPARE) == 0) continue;
            return -errno;
        }
        b += x.result * d->ch;
        frames -= (unsigned)x.result;
    }
    return 0;
}

/* ---- hearing ---- */

static const char *card, *cap_dev, *play_dev;

static void *hear(void *_) {
    (void)_;
    pcm d;
    int r = pcm_wait(&d, card, cap_dev, 0);
    if (r) {
        problem("the call can not be heard", -r);
        return 0;
    }
    fprintf(stderr, "capture %u Hz x%u, %u x %u\n", d.rate, d.ch, d.period, d.periods);
    int16_t *in = malloc(d.period * d.ch * 2), *o = malloc((size_t)d.period * 4 + 8);
    while (running) {
        if ((r = xfer(&d, in, d.period, 0))) {
            problem("the call's sound stopped", -r);
            break;
        }
        unsigned n = 0;
        if (d.rate == 48000) { /* mean of three: enough for a telephone's 4 kHz */
            for (unsigned i = 0; i + 2 < d.period; i += 3)
                o[n++] = (int16_t)((in[i * d.ch] + in[(i + 1) * d.ch] + in[(i + 2) * d.ch]) / 3);
        } else if (d.rate == 8000) {
            for (unsigned i = 0; i < d.period; i++) {
                int a = in[i * d.ch], b = i + 1 < d.period ? in[(i + 1) * d.ch] : a;
                o[n++] = (int16_t)a;
                o[n++] = (int16_t)((a + b) / 2);
            }
        } else
            for (unsigned i = 0; i < d.period; i++) o[n++] = in[i * d.ch];
        for (unsigned k = 0; k < n; k += 1024) emit(0, o + k, (n - k > 1024 ? 1024 : n - k) * 2);
    }
    close(d.fd);
    return 0;
}

/* ---- speaking ---- */

static pthread_mutex_t q_lock = PTHREAD_MUTEX_INITIALIZER;
static int16_t *q;               /* ring of KEEP samples */
static uint64_t q_in, q_out;     /* samples ever queued / taken */
static struct { uint64_t at; uint32_t id; } marks[64];
static int nmarks;

static void *speak(void *_) {
    (void)_;
    pcm d;
    int r = pcm_wait(&d, card, play_dev, 1);
    if (r) {
        problem("bia can not speak in the call", -r);
        return 0;
    }
    fprintf(stderr, "playback %u Hz x%u, %u x %u\n", d.rate, d.ch, d.period, d.periods);
    unsigned want = d.period * RATE / d.rate; /* 16 kHz samples in a period */
    int16_t *in = calloc(want + 1, 2), *o = calloc((size_t)d.period * d.ch, 2), last = 0;
    int going = 0;
    /* marks taken from the queue are told once their sound has left the card's buffer */
    struct { uint32_t id; unsigned left; } told[64];
    int ntold = 0;
    while (running) {
        unsigned n = 0;
        pthread_mutex_lock(&q_lock);
        uint64_t have = q_in - q_out;
        if (!going && have && (have >= PREBUFFER || nmarks)) going = 1;
        if (going)
            for (; n < want && q_out < q_in; n++) in[n] = q[q_out++ % KEEP];
        if (q_out == q_in) going = 0;
        while (nmarks && marks[0].at <= q_out && ntold < 64) {
            told[ntold].id = marks[0].id;
            told[ntold++].left = d.periods + 1;
            memmove(marks, marks + 1, sizeof marks[0] * (size_t)--nmarks);
        }
        pthread_mutex_unlock(&q_lock);
        memset(in + n, 0, (want - n) * 2);
        for (unsigned i = 0; i < d.period; i++) {
            int v;
            if (d.rate == 48000) {
                int a = i / 3 ? in[i / 3 - 1] : last, b = in[i / 3 < want ? i / 3 : want - 1];
                v = a + (b - a) * (int)(i % 3 + 1) / 3;
            } else if (d.rate == 8000)
                v = (in[i * 2] + in[i * 2 + 1]) / 2;
            else
                v = in[i];
            for (unsigned c = 0; c < d.ch; c++) o[i * d.ch + c] = (int16_t)v;
        }
        last = in[want - 1];
        if ((r = xfer(&d, o, d.period, 1))) {
            problem("bia's voice stopped", -r);
            break;
        }
        for (int i = 0; i < ntold;) {
            if (--told[i].left) {
                i++;
                continue;
            }
            uint8_t b[4] = {told[i].id >> 24, told[i].id >> 16, told[i].id >> 8, told[i].id};
            emit(2, b, 4);
            memmove(told + i, told + i + 1, sizeof told[0] * (size_t)(--ntold - i));
        }
    }
    close(d.fd);
    return 0;
}

static void commands(void) {
    static uint8_t b[65536];
    uint8_t h[3];
    while (running && all(0, h, 3, 0) == 0) {
        size_t n = (size_t)h[1] << 8 | h[2];
        if (all(0, b, n, 0) < 0) break;
        pthread_mutex_lock(&q_lock);
        switch (h[0]) {
        case 0:
            for (size_t i = 0; i + 1 < n && q_in - q_out < KEEP; i += 2)
                q[q_in++ % KEEP] = (int16_t)(b[i] | b[i + 1] << 8);
            break;
        case 1:
            q_out = q_in;
            nmarks = 0;
            break;
        case 2:
            if (n == 4 && nmarks < 64) {
                marks[nmarks].at = q_in;
                marks[nmarks++].id = (uint32_t)b[0] << 24 | (uint32_t)b[1] << 16 | (uint32_t)b[2] << 8 | b[3];
            }
            break;
        }
        pthread_mutex_unlock(&q_lock);
    }
}

int main(int argc, char **argv) {
    if (argc < 4 || ctl_open(argv[2]) < 0) {
        fprintf(stderr, "no sound card: %s\n", strerror(errno));
        return 2;
    }
    if (!strcmp(argv[1], "probe")) {
        struct snd_ctl_elem_info i;
        for (int k = 3; k < argc; k++)
            if (ctl_info(argv[k], &i) < 0) {
                fprintf(stderr, "no control \"%s\"\n", argv[k]);
                return 1;
            }
        return 0;
    }
    if (!strcmp(argv[1], "restore")) {
        restore_file(argv[3]);
        return 0;
    }
    if (strcmp(argv[1], "run") || argc < 7) return 2;
    card = argv[2];
    cap_dev = argv[3];
    play_dev = argv[4];
    restore_file(argv[5]); /* an earlier run was killed: its levels first */
    snprintf(state_file, sizeof state_file, "%s", argv[5]);
    signal(SIGPIPE, SIG_IGN);
    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);
    signal(SIGHUP, on_signal);
    q = malloc((size_t)KEEP * 2);
    FILE *f = fopen(state_file, "w");
    for (int k = 6; k < argc && nsaved < MAX_CTL; k++) {
        char *eq = strrchr(argv[k], '=');
        if (!eq) continue;
        *eq = 0;
        long v[2];
        v[0] = v[1] = atol(eq + 1);
        snprintf(saved[nsaved].name, sizeof saved[0].name, "%s", argv[k]);
        if (ctl_get(argv[k], saved[nsaved].old, &saved[nsaved].n) < 0) continue;
        if (f) {
            fprintf(f, "%u %ld %ld %s\n", saved[nsaved].n, saved[nsaved].old[0], saved[nsaved].old[1], argv[k]);
            fflush(f);
        }
        unsigned n = saved[nsaved++].n;
        ctl_set(argv[k], v, n);
    }
    if (f) fclose(f);
    pthread_t a, b;
    pthread_create(&a, 0, hear, 0);
    pthread_create(&b, 0, speak, 0);
    commands();
    running = 0;
    usleep(120000); /* the devices close before their routes go */
    restore();
    _exit(0);
}
