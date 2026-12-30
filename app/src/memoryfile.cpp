#include "memoryfile.h"

#include <sys/mman.h>

using namespace Qt::StringLiterals;

MemoryFile::Pointer MemoryFile::create()
{
    const int descriptor = memfd_create("kommissar", MFD_CLOEXEC);
    auto file = std::make_shared<QFile>();
    if (descriptor < 0
        || !file->open(descriptor, QIODevice::ReadWrite | QIODevice::Unbuffered, QFileDevice::AutoCloseHandle)) {
        return nullptr;
    }
    return file;
}

MemoryFile::Pointer MemoryFile::reopen(const Pointer &file)
{
    auto other = std::make_shared<QFile>(u"/proc/self/fd/%1"_s.arg(file->handle()));
    if (!other->open(QIODevice::ReadWrite | QIODevice::Unbuffered)) {
        return nullptr;
    }
    return other;
}
