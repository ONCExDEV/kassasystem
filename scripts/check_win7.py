"""Fails if the program uses a system DLL or function that Windows 7 does not have."""
import struct
import sys

OK = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "cfgmgr32.dll", "comctl32.dll", "comdlg32.dll",
    "crypt32.dll", "dnsapi.dll", "dwmapi.dll", "dwrite.dll", "gdi32.dll", "imm32.dll", "iphlpapi.dll",
    "kernel32.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll", "propsys.dll", "secur32.dll",
    "setupapi.dll", "shell32.dll", "shlwapi.dll", "uiautomationcore.dll", "user32.dll", "userenv.dll",
    "uxtheme.dll", "winmm.dll", "winspool.drv", "ws2_32.dll",
}
# Loaded late, and only through ole32.dll (see `delay_load` in src/main.rs):
# so only functions ole32.dll has on Windows 7 may be used from them.
THROUGH_OLE32 = {"combase.dll"}
OLE32 = {"CoCreateFreeThreadedMarshaler", "CoTaskMemAlloc", "CoTaskMemFree", "CoTaskMemRealloc"}
# Exist in these DLLs only since Windows 8 or 10.
NEW = {
    "GetSystemTimePreciseAsFileTime", "WaitOnAddress", "WakeByAddressSingle", "WakeByAddressAll", "ProcessPrng",
    "CreateFile2", "SetThreadDescription", "GetDpiForWindow", "GetDpiForSystem", "EnableNonClientDpiScaling",
    "SetProcessDpiAwarenessContext", "GetTempPath2W", "PathCchCanonicalizeEx", "GetPointerInfo",
    "GetPointerPenInfo", "GetPointerTouchInfo", "GetPointerFrameInfoHistory", "SkipPointerFrameMessages",
}

data = open(sys.argv[1], "rb").read()
u16 = lambda o: struct.unpack_from("<H", data, o)[0]
u32 = lambda o: struct.unpack_from("<I", data, o)[0]
u64 = lambda o: struct.unpack_from("<Q", data, o)[0]
pe = u32(0x3C)
optional = pe + 24
table = optional + u16(pe + 20)
sections = [(u32(s + 12), max(u32(s + 8), u32(s + 16)), u32(s + 20)) for s in (table + i * 40 for i in range(u16(pe + 6)))]


def offset(rva):
    return next(raw + rva - start for start, size, raw in sections if start <= rva < start + size)


def text(o):
    return data[o : data.index(b"\0", o)].decode()


problems = []
if (u16(optional + 48), u16(optional + 50)) > (6, 1):
    problems.append("the subsystem version is newer than 6.1")
entry = offset(u32(optional + 112 + 8))
count = 0
while u32(entry + 12):
    dll = text(offset(u32(entry + 12))).lower()
    if dll not in OK:
        problems.append(dll)
    thunk = offset(u32(entry) or u32(entry + 16))
    while u64(thunk):
        if not u64(thunk) >> 63:
            name = text(offset(u64(thunk)) + 2)
            count += 1
            if name in NEW:
                problems.append(f"{dll}: {name}")
        thunk += 8
    entry += 20
late = u32(optional + 112 + 13 * 8)
while late and u32(offset(late) + 4):
    d = offset(late)
    dll = text(offset(u32(d + 4))).lower()
    thunk = offset(u32(d + 16))
    while u64(thunk):
        name = "#" if u64(thunk) >> 63 else text(offset(u64(thunk)) + 2)
        count += 1
        if dll in THROUGH_OLE32 and name not in OLE32:
            problems.append(f"{dll} (late, through ole32.dll): {name}")
        elif dll not in OK | THROUGH_OLE32 or name in NEW:
            problems.append(f"{dll} (late): {name}")
        thunk += 8
    if dll in THROUGH_OLE32 and b"combase.dll: using ole32.dll" not in data:
        problems.append(f"{dll} is loaded late, but not through ole32.dll")
    late += 32
if problems:
    sys.exit("Not for Windows 7: " + ", ".join(problems))
print(f"{count} imports checked, fine for Windows 7")
