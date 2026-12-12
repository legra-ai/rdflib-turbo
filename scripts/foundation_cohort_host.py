"""Read-only host context for interpreting retained performance measurements."""

import importlib
import os
import platform
import time
from pathlib import Path


def frequency_policies(root):
    """Record exposed Linux cpufreq policies; absence is never a stability claim."""
    result = []
    for policy in sorted((root / "devices/system/cpu/cpufreq").glob("policy*")):
        governor = policy / "scaling_governor"
        current = policy / "scaling_cur_freq"
        result.append(
            {
                "policy": policy.name,
                "governor": governor.read_text().strip() if governor.exists() else None,
                "current_khz": int(current.read_text()) if current.exists() else None,
            }
        )
    return result


def process_usage():
    """Load Unix telemetry only after the supported collector host is admitted."""
    resource = importlib.import_module("resource")
    usage = resource.getrusage(resource.RUSAGE_SELF)
    return {
        "user_seconds": usage.ru_utime,
        "system_seconds": usage.ru_stime,
        "voluntary_context_switches": usage.ru_nvcsw,
        "involuntary_context_switches": usage.ru_nivcsw,
    }


def snapshot(sys_root=Path("/sys")):
    """Observe conditions without pinning CPUs, changing governors, or admitting samples."""
    system = platform.system()
    if system not in {"Linux", "Darwin"}:
        raise ValueError(f"Unsupported host context collector: {system}")
    policies = frequency_policies(sys_root) if system == "Linux" else []
    return {
        "monotonic_ns": time.monotonic_ns(),
        "kernel": platform.release(),
        "load_average": list(os.getloadavg()),
        "affinity": sorted(os.sched_getaffinity(0)) if system == "Linux" else None,
        "frequency_policies": policies,
        "frequency_status": ("exposed" if policies else "not-exposed")
        if system == "Linux"
        else f"not-collected-on-{system}",
        "process": process_usage(),
    }
