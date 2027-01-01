#include "7z.h"
#include "7zCrc.h"

/* Xinyi supplies the input stream, the allocator and terminal output. */
extern int xinyi_archive_read(const void *input, UInt32 offset, void *data, size_t size);
extern void *xinyi_archive_alloc(size_t size);
extern void xinyi_archive_free(void *data);
extern void xinyi_archive_entry(const UInt16 *name, size_t length, UInt64 size, int directory);

enum { ArchiveLimit = 100, MaxEntries = 4096, MaxNameUnits = 256 };
enum { ReadBufferSize = 8192, MaxTestBytes = 8 * 1024 * 1024 };

typedef struct {
    ISeekInStream vt;
    const void *input;
    UInt32 length;
    UInt32 position;
} ArchiveStream;

static SRes archive_read(ISeekInStreamPtr stream, void *buffer, size_t *size)
{
    ArchiveStream *file = (ArchiveStream *)stream;
    size_t request = file->length - file->position;
    if (request > *size)
        request = *size;
    *size = 0;
    if (request == 0)
        return SZ_OK;
    int result = xinyi_archive_read(file->input, file->position, buffer, request);
    if (result < 0 || (size_t)result > request)
        return SZ_ERROR_READ;
    file->position += (UInt32)result;
    *size = (size_t)result;
    return SZ_OK;
}

static SRes archive_seek(ISeekInStreamPtr stream, Int64 *offset, ESzSeek origin)
{
    ArchiveStream *file = (ArchiveStream *)stream;
    Int64 base;
    switch (origin) {
    case SZ_SEEK_SET: base = 0; break;
    case SZ_SEEK_CUR: base = file->position; break;
    case SZ_SEEK_END: base = file->length; break;
    default: return SZ_ERROR_PARAM;
    }
    if (*offset < -base || *offset > (Int64)file->length - base)
        return SZ_ERROR_INPUT_EOF;
    *offset += base;
    file->position = (UInt32)*offset;
    return SZ_OK;
}

static void *archive_alloc(ISzAllocPtr allocator, size_t size)
{
    (void)allocator;
    return xinyi_archive_alloc(size);
}

static void archive_free(ISzAllocPtr allocator, void *data)
{
    (void)allocator;
    xinyi_archive_free(data);
}

static const ISzAlloc allocator = { archive_alloc, archive_free };

static void list_archive(const CSzArEx *archive)
{
    for (UInt32 entry = 0; entry < archive->NumFiles; ++entry) {
        UInt16 name[MaxNameUnits];
        size_t units = SzArEx_GetFileNameUtf16(archive, entry, NULL);
        if (units > 0 && units <= MaxNameUnits)
            SzArEx_GetFileNameUtf16(archive, entry, name);
        xinyi_archive_entry(name, units, SzArEx_GetFileSize(archive, entry),
                            SzArEx_IsDir(archive, entry) != 0);
    }
}

static SRes test_archive(const CSzArEx *archive, ILookInStreamPtr stream)
{
    UInt64 remaining = MaxTestBytes;
    for (UInt32 folder = 0; folder < archive->db.NumFolders; ++folder) {
        UInt64 size = SzAr_GetFolderUnpackSize(&archive->db, folder);
        if (size > remaining)
            return ArchiveLimit;
        remaining -= size;
    }

    UInt32 block = (UInt32)-1;
    Byte *decoded = NULL;
    size_t capacity = 0;
    SRes result = SZ_OK;
    for (UInt32 entry = 0; entry < archive->NumFiles; ++entry) {
        if (SzArEx_IsDir(archive, entry))
            continue;
        size_t offset, length;
        result = SzArEx_Extract(archive, stream, entry, &block, &decoded, &capacity,
                                &offset, &length, &allocator, &allocator);
        if (result != SZ_OK)
            break;
    }
    ISzAlloc_Free(&allocator, decoded);
    return result;
}

int sevenzip_run(const void *input, UInt32 size, int test, UInt32 *entries)
{
    ArchiveStream file = { { archive_read, archive_seek }, input, size, 0 };
    CLookToRead2 reader;
    LookToRead2_CreateVTable(&reader, 0);
    LookToRead2_INIT(&reader);
    reader.realStream = &file.vt;
    reader.bufSize = ReadBufferSize;
    reader.buf = ISzAlloc_Alloc(&allocator, reader.bufSize);
    if (!reader.buf)
        return SZ_ERROR_MEM;

    CSzArEx archive;
    CrcGenerateTable();
    SzArEx_Init(&archive);
    SRes result = SzArEx_Open(&archive, &reader.vt, &allocator, &allocator);
    if (result == SZ_OK) {
        *entries = archive.NumFiles;
        if (archive.NumFiles > MaxEntries)
            result = ArchiveLimit;
        else if (test)
            result = test_archive(&archive, &reader.vt);
        else
            list_archive(&archive);
    }
    SzArEx_Free(&archive, &allocator);
    ISzAlloc_Free(&allocator, reader.buf);
    return result;
}
