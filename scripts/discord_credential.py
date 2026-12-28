"""Per-user Windows credential for the Smooth Discord bot. No console output."""
import ctypes as c
from ctypes import wintypes as w

GENERIC = 1
LOCAL_MACHINE = 2
NOT_FOUND = 1168


class Credential(c.Structure):
    _fields_ = [
        ("Flags", w.DWORD), ("Type", w.DWORD), ("TargetName", w.LPWSTR),
        ("Comment", w.LPWSTR), ("LastWritten", w.FILETIME),
        ("CredentialBlobSize", w.DWORD), ("CredentialBlob", c.c_void_p),
        ("Persist", w.DWORD), ("AttributeCount", w.DWORD), ("Attributes", c.c_void_p),
        ("TargetAlias", w.LPWSTR), ("UserName", w.LPWSTR),
    ]


api = c.WinDLL("advapi32", use_last_error=True)
api.CredReadW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.POINTER(c.POINTER(Credential))]
api.CredFree.argtypes = [c.c_void_p]
api.CredFree.restype = None
api.CredWriteW.argtypes = [c.POINTER(Credential), w.DWORD]
api.CredDeleteW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD]


def target(application):
    return f"Smooth/DiscordBot/{int(application)}"


def read(application):
    entry = c.POINTER(Credential)()
    if not api.CredReadW(target(application), GENERIC, 0, c.byref(entry)):
        if c.get_last_error() == NOT_FOUND:
            return None
        raise c.WinError(c.get_last_error())
    try:
        data = entry.contents
        return c.string_at(data.CredentialBlob, data.CredentialBlobSize).decode("utf-16-le")
    finally:
        api.CredFree(entry)


def save(application, token):
    buf = c.create_unicode_buffer(token)
    entry = Credential(Type=GENERIC, TargetName=target(application), Persist=LOCAL_MACHINE,
                       UserName="Smooth", CredentialBlob=c.addressof(buf),
                       CredentialBlobSize=c.sizeof(buf)-c.sizeof(c.c_wchar))
    try:
        if not api.CredWriteW(c.byref(entry), 0):
            raise c.WinError(c.get_last_error())
    finally:
        c.memset(c.addressof(buf), 0, c.sizeof(buf))


def forget(application):
    if not api.CredDeleteW(target(application), GENERIC, 0) and c.get_last_error() != NOT_FOUND:
        raise c.WinError(c.get_last_error())
