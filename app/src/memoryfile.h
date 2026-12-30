#pragma once

#include <QFile>

#include <memory>

/**
 * Files that exist only in memory, for documents and their pages.
 *
 * Nothing personal is left behind on a disk this way, and what is reviewed is
 * certainly what is saved, because no other program can change it.
 */
namespace MemoryFile {

using Pointer = std::shared_ptr<QFile>;

/** Returns null if there is no memory left. */
[[nodiscard]] Pointer create();

/** Opens the same file once more, with a position of its own. */
[[nodiscard]] Pointer reopen(const Pointer &file);

}
