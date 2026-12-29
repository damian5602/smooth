"""Read Linux kernel counters and the NVIDIA driver without a polling daemon."""
import ctypes as C
from pathlib import Path
import re
import time


def read(path):
    try:
        return path.read_text(errors="replace").strip()
    except OSError:
        return ""


def number(path):
    text = read(path)
    return int(text) if text.isdecimal() else None


def scaled(value, unit, limit):
    if value is not None and 0 <= value <= limit * unit:
        return round(value / unit, 1)


def cpu_times(path):
    try:
        with path.open() as f:
            name, *fields = f.readline().split()
        # guest and guest_nice are already included in user and nice.
        values = list(map(int, fields[:8]))
        if name == "cpu" and len(values) >= 5:
            return sum(values), values[3] + values[4]
    except (OSError, ValueError):
        pass
    return None


def load(previous, current):
    if previous and current:
        elapsed = current[0] - previous[0]
        idle = current[1] - previous[1]
        if elapsed > 0 and 0 <= idle <= elapsed:
            return round(100 * (elapsed - idle) / elapsed, 1)


def cpu_temperature(devices):
    values = []
    for device in devices:
        if read(device / "name") not in {"k10temp", "coretemp", "cpu_thermal", "cpu_thermal_zone"}:
            continue
        sensors = []
        for path in device.glob("temp[0-9]*_input"):
            label = read(path.with_name(path.name.replace("_input", "_label")))
            temp = scaled(number(path), 1000, 150)
            if temp is None:
                continue
            if label == "Tdie" or label.startswith("Package id "):
                priority = 0
            elif label == "Tctl":
                priority = 1
            elif not label or label.startswith(("Core ", "Tccd")):
                priority = 2
            else:
                continue
            sensors.append((priority, -temp))
        if sensors:
            values.append(-min(sensors)[1])
    return max(values, default=None)


class Nvidia:
    """NVML is installed with the proprietary driver. Bind by PCI address, not GPU order."""
    def __init__(self):
        self.lib = None
        try:
            lib = C.CDLL("libnvidia-ml.so.1")
            if lib.nvmlInit_v2() == 0:
                self.lib = lib
        except (OSError, AttributeError):
            pass

    def close(self):
        if self.lib:
            self.lib.nvmlShutdown()
            self.lib = None

    def sample(self, pci):
        handle = C.c_void_p()
        if not self.lib or self.lib.nvmlDeviceGetHandleByPciBusId_v2(pci.encode(), C.byref(handle)):
            return {}
        info = {}
        name = C.create_string_buffer(128)
        if not self.lib.nvmlDeviceGetName(handle, name, len(name)):
            info["name"] = name.value.decode(errors="replace")
        # nvmlUtilization_t contains two unsigned ints, GPU and memory.
        rates = (C.c_uint * 2)()
        if not self.lib.nvmlDeviceGetUtilizationRates(handle, rates):
            info["load"] = scaled(rates[0], 1, 100)
        value = C.c_uint()
        if not self.lib.nvmlDeviceGetTemperature(handle, 0, C.byref(value)):
            info["temp_c"] = scaled(value.value, 1, 150)
        if not self.lib.nvmlDeviceGetPowerUsage(handle, C.byref(value)):
            info["watts"] = scaled(value.value, 1000, 3000)
        return info


class Monitor:
    def __init__(self, root=Path("/")):
        self.proc = root / "proc"
        self.devices = root / "sys/class"
        self.previous = None
        self.energy = {}
        self.nvidia = None
        model = next((line.partition(":")[2].strip() for line in read(self.proc / "cpuinfo").splitlines()
                      if line.startswith("model name")), "")
        self.name = model or "CPU"

    def close(self):
        if self.nvidia:
            self.nvidia.close()

    def watts(self, path, now):
        energy = number(path)
        old = self.energy.pop(path, None)
        if energy is None:
            return None
        self.energy[path] = now, energy
        if not old or not 0 < now - old[0] <= 15:
            return None
        delta = energy - old[1]
        if delta < 0:
            limit = number(path.parent / "max_energy_range_uj")
            if not limit or old[1] > limit:
                return None
            delta += limit
        return scaled(delta, (now - old[0]) * 1_000_000, 3000)

    def packages(self, devices, now):
        # Only package counters. Adding nested core/DRAM zones would count energy twice.
        paths = [zone / "energy_uj" for zone in (self.devices / "powercap").glob("*rapl:*")
                 if zone.name.count(":") == 1 and read(zone / "name").startswith("package-")]
        if not paths:
            paths = [label.with_name(label.name.replace("_label", "_input"))
                     for dev in devices if read(dev / "name") == "amd_energy"
                     for label in dev.glob("energy*_label") if read(label).startswith("Esocket")]
        values = [self.watts(path, now) for path in paths]
        if values and None not in values:
            return round(sum(values), 1)

    def gpus(self, now):
        cards = {}
        for card in sorted((self.devices / "drm").glob("card[0-9]*")):
            if not re.fullmatch(r"card\d+", card.name):
                continue
            dev = card / "device"
            vendor = read(dev / "vendor")
            if vendor not in ("0x1002", "0x8086", "0x10de"):
                continue
            cards[dev.resolve().name] = dev, vendor
        for dev in (self.proc / "driver/nvidia/gpus").glob("*"):
            cards.setdefault(dev.name, (dev, "0x10de"))
        for pci, (dev, vendor) in cards.items():
            brand = {"0x1002": "AMD", "0x8086": "Intel", "0x10de": "NVIDIA"}[vendor]
            name = read(dev / "product_name") or f"{brand} · {pci}"
            info = dict(id=pci, name=name, load=None, temp_c=None, watts=None)
            # Do not wake a suspended discrete GPU on a hybrid laptop.
            if read(dev / "power/runtime_status") != "suspended":
                info["load"] = scaled(number(dev / "gpu_busy_percent"), 1, 100)
                for hw in (dev / "hwmon").glob("hwmon*"):
                    if read(hw / "name") not in ("amdgpu", "i915", "xe", "nouveau", "nvidia"):
                        continue
                    info["temp_c"] = scaled(number(hw / "temp1_input"), 1000, 150)
                    power = number(hw / "power1_average")
                    if power is None:
                        power = number(hw / "power1_input")
                    info["watts"] = self.watts(hw / "energy1_input", now) if power is None else scaled(power, 1_000_000, 3000)
                    break
                if vendor == "0x10de":
                    if self.nvidia is None:
                        self.nvidia = Nvidia()
                    try:
                        info.update(self.nvidia.sample(pci))
                    except AttributeError:
                        pass  # Older NVML versions may lack individual entry points.
            yield info

    def sample(self):
        now = time.monotonic()
        current = cpu_times(self.proc / "stat")
        devices = list((self.devices / "hwmon").glob("hwmon*"))
        cpu = dict(id="cpu", name=self.name, load=load(self.previous, current),
                   temp_c=cpu_temperature(devices), watts=self.packages(devices, now))
        self.previous = current
        return {"cpu": cpu, "gpus": list(self.gpus(now))}
