import contextlib
import ctypes
import errno
import os
import stat
import sys
import time


_acl_system = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
_get_acl = _acl_system.acl_get_fd_np
_get_acl.argtypes = (ctypes.c_int, ctypes.c_int)
_get_acl.restype = ctypes.c_void_p
_free_acl = _acl_system.acl_free
_free_acl.argtypes = (ctypes.c_void_p,)

def require_no_acl(fd):
    ctypes.set_errno(0)
    acl = _get_acl(fd, 0x100)  # Darwin ACL_TYPE_EXTENDED
    error = ctypes.get_errno()
    if acl is not None:
        _free_acl(acl)
        raise PermissionError("Unexpected extended ACL on release-wake path")
    if error != errno.ENOENT:
        raise OSError(error or errno.EIO, "Cannot verify release-wake ACL")

def checked_directory(stack, name, owner, parent=None):
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    fd = os.open(name, flags, dir_fd=parent)
    stack.callback(os.close, fd)
    info = os.fstat(fd)
    if info.st_uid != owner or info.st_mode & 0o022:
        raise PermissionError("Untrusted release-wake directory")
    require_no_acl(fd)
    return fd

def system_base(stack):
    fd = checked_directory(stack, "/", 0)
    for component in ("private", "var", "db"):
        fd = checked_directory(stack, component, 0, fd)
    return fd

def checked_signal(stack, folder, owner, group, access):
    fd = os.open("signal", access | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
    stack.callback(os.close, fd)
    info = os.fstat(fd)
    if (
        not stat.S_ISREG(info.st_mode)
        or info.st_nlink != 1
        or (info.st_uid, info.st_gid) != (owner, group)
        or stat.S_IMODE(info.st_mode) != 0o660
    ):
        raise PermissionError("Untrusted release-wake marker")
    require_no_acl(fd)
    return fd


def provision(stack, parent, group):
    if os.geteuid() != 0:
        raise PermissionError("Release-wake provisioning requires the Nix activation owner")

    created = False
    try:
        os.mkdir("release-wake", 0o700, dir_fd=parent)
        created = True
    except FileExistsError:
        pass

    folder = checked_directory(stack, "release-wake", 0, parent)
    if created:
        os.fchmod(folder, 0o755)
        require_no_acl(folder)
    if stat.S_IMODE(os.fstat(folder).st_mode) != 0o755:
        raise PermissionError("Release-wake directory must be root-owned at mode 0755")

    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_NONBLOCK
    try:
        fd = os.open("signal", flags, 0o600, dir_fd=folder)
    except FileExistsError:
        pass
    else:
        stack.callback(os.close, fd)
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != 0:
            raise PermissionError("New release-wake marker is not a private regular file")
        require_no_acl(fd)
        os.fchown(fd, 0, group)
        os.fchmod(fd, 0o660)

    checked_signal(stack, folder, 0, group, os.O_RDONLY)


def observe(stack, parent, group):
    folder = checked_directory(stack, "release-wake", 0, parent)
    fd = checked_signal(stack, folder, 0, group, os.O_RDONLY)
    marker = os.fstat(fd).st_mtime_ns
    print(f"release-wake-shadow: observed_ns={time.time_ns()} marker_ns={marker}")


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("provision", "observe"):
        raise SystemExit("usage: release-wake-marker.py provision|observe GROUP_ID")
    group = int(sys.argv[2])
    operation = provision if sys.argv[1] == "provision" else observe
    with contextlib.ExitStack() as stack:
        operation(stack, system_base(stack), group)


if __name__ == "__main__":
    main()
