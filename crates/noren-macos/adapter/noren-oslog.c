// os_log is a macro (it needs a constant format), so Rust calls it through this shim.
#include <os/log.h>

static os_log_t noren_log;

// level: 0 error, 1 warn, 2 info, 3 debug.
void noren_os_log(int level, const char *msg) {
    if (!noren_log) noren_log = os_log_create("io.github.chauveaul.noren", "noren");
    os_log_type_t t = level == 0 ? OS_LOG_TYPE_ERROR
                    : level == 1 ? OS_LOG_TYPE_DEFAULT
                    : level == 2 ? OS_LOG_TYPE_INFO
                                 : OS_LOG_TYPE_DEBUG;
    os_log_with_type(noren_log, t, "%{public}s", msg);
}
