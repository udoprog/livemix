//! Types to interact with raw memory.

use core::any;
use core::fmt;
use core::marker::PhantomData;
use core::mem::{self, MaybeUninit};
use core::ptr::NonNull;

use core::slice;
use std::collections::HashMap;
use std::io;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;

use anyhow::ensure;
use anyhow::{Result, bail};
use protocol::flags;
use protocol::id;
use slab::Slab;
use tracing::Level;
use zerocopy::BytesInhabited;

/// Mappings [`File::drop`] has released. An address cannot answer this: the
/// moment one is unmapped another thread may map the same page, which is what
/// made asking `/proc/self/maps` flake.
#[cfg(test)]
pub(crate) static UNMAPPED: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

#[derive(Debug)]
pub(crate) struct File {
    file: usize,
    ty: id::DataType,
    // Keep the descriptor alive until every mapped view is released.
    _fd: OwnedFd,
    users: u32,
    region: Option<Region<[MaybeUninit<u8>]>>,
}

impl Drop for File {
    fn drop(&mut self) {
        let Some(region) = self.region.take() else {
            return;
        };

        if region.size == 0 {
            return;
        }

        // SAFETY: the base mapping `Memory::insert` made, dropped only once
        // `users` says every view derived from it has gone.
        let failed = unsafe { libc::munmap(region.ptr.as_ptr().cast(), region.size) == -1 };

        #[cfg(test)]
        if !failed {
            UNMAPPED.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }

        if failed {
            tracing::error!(
                file = self.file,
                "Failed to unmap memory: {}",
                io::Error::last_os_error()
            );
        }
    }
}

/// A non-owning view of memory, whose lifetime is managed by its caller.
///
/// # Examples
///
/// ```
/// use client::memory::Region;
///
/// let mut data = [0u8; 1024];
///
/// let region = unsafe { Region::from_slice(0, &mut data[..]) };
///
/// assert_eq!(region.len(), 1024);
/// assert_eq!(region.as_ptr(), data.as_ptr());
/// # Ok::<_, anyhow::Error>(())
/// ```
#[must_use]
pub struct Region<T>
where
    T: ?Sized,
{
    file: usize,
    size: usize,
    ptr: NonNull<()>,
    _marker: PhantomData<*mut T>,
}

impl Region<[MaybeUninit<u8>]> {
    /// Add the given size aligned to the specified alignment to the region.
    pub fn offset(&self, offset: usize, align: usize) -> Result<Self> {
        ensure!(align != 0, "Alignment must be nonzero");
        let offset = offset
            .checked_next_multiple_of(align)
            .ok_or_else(|| anyhow::anyhow!("Aligned offset overflows"))?;

        if offset > self.size {
            bail!("Offset {offset} is larger than region size {}", self.size);
        }

        let ptr = unsafe {
            let ptr = self.as_ptr().wrapping_add(offset);
            NonNull::new_unchecked(ptr.cast_mut())
        };

        Ok(Region {
            file: self.file,
            size: self.size - offset,
            ptr: ptr.cast(),
            _marker: PhantomData,
        })
    }
}

impl<T> Region<[T]> {
    /// Construct a new region from a slice.
    ///
    /// # Safety
    /// The storage must outlive every derived region and access. Access through
    /// the original slice and region aliases must obey Rust aliasing rules.
    ///
    /// ```compile_fail
    /// use client::memory::Region;
    /// let mut bytes = [0u8; 8];
    /// let region = Region::from_slice(0, &mut bytes);
    /// ```
    pub unsafe fn from_slice(file: usize, data: &mut [T]) -> Self {
        Self {
            file,
            size: data.len(),
            ptr: unsafe { NonNull::new_unchecked(data.as_mut_ptr()).cast() },
            _marker: PhantomData,
        }
    }

    /// Slice the region to the given offset and size.
    pub fn slice(&self, offset: usize, size: usize) -> Option<Self> {
        if offset.checked_add(size)? > self.size {
            return None;
        }

        let ptr = unsafe {
            let ptr = self.as_ptr().wrapping_add(offset);
            NonNull::new_unchecked(ptr.cast_mut())
        };

        Some(Region {
            file: self.file,
            size,
            ptr: ptr.cast(),
            _marker: PhantomData,
        })
    }

    /// Cast the region to a different type.
    ///
    /// ```compile_fail
    /// use client::memory::Region;
    /// fn restricted(region: Region<[u8]>) {
    ///     let _ = region.cast::<bool>();
    /// }
    /// ```
    #[inline]
    pub fn cast<U: BytesInhabited>(&self) -> Result<Region<U>> {
        const {
            assert!(mem::size_of::<U>() > 0);
        }

        ensure!(
            self.ptr
                .as_ptr()
                .addr()
                .is_multiple_of(mem::align_of::<U>()),
            "Region<{}> pointer {:p} must be aligned to 0x{:x}",
            any::type_name::<U>(),
            self.ptr.as_ptr(),
            mem::align_of::<U>()
        );

        let size = self
            .size
            .checked_mul(mem::size_of::<T>())
            .ok_or_else(|| anyhow::anyhow!("Region byte size overflows"))?;

        ensure!(
            size == mem::size_of::<U>(),
            "Region<{}> cast size {} must match {}",
            any::type_name::<U>(),
            mem::size_of::<U>(),
            size
        );

        Ok(Region {
            file: self.file,
            size: mem::size_of::<U>(),
            ptr: self.ptr.cast(),
            _marker: PhantomData,
        })
    }

    /// Cast the region to a different type.
    ///
    /// ```compile_fail
    /// use client::memory::Region;
    /// fn restricted(region: Region<[u8]>) {
    ///     let _ = region.cast_array::<bool>();
    /// }
    /// ```
    #[inline]
    pub fn cast_array<U: BytesInhabited>(&self) -> Result<Region<[U]>> {
        const {
            assert!(
                mem::size_of::<U>() > 0,
                "Region must be cast to non-zero sized types"
            );
        }

        ensure!(
            self.ptr
                .as_ptr()
                .addr()
                .is_multiple_of(mem::align_of::<U>()),
            "Region<[{}]> pointer must be aligned to {}",
            any::type_name::<U>(),
            mem::align_of::<U>()
        );

        let size = self
            .size
            .checked_mul(mem::size_of::<T>())
            .ok_or_else(|| anyhow::anyhow!("Region byte size overflows"))?;

        ensure!(
            size.is_multiple_of(mem::size_of::<U>()),
            "Region<[{}]> cast array size {} must evenly divide {}",
            any::type_name::<U>(),
            mem::size_of::<U>(),
            size
        );

        let size = size / mem::size_of::<U>();

        Ok(Region {
            file: self.file,
            size,
            ptr: self.ptr.cast(),
            _marker: PhantomData,
        })
    }

    /// Cast the array to a different type.
    ///
    /// # Safety
    ///
    /// The pointer must be aligned for `U`, and every element must be valid
    /// as `U` before it is read. The backing storage must remain live.
    #[inline]
    pub unsafe fn cast_array_unchecked<U>(&self) -> Region<[U]> {
        const {
            assert!(mem::size_of::<U>() == mem::size_of::<T>());
        }

        Region {
            file: self.file,
            size: self.size,
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }

    /// Limit the size of the region.
    ///
    /// # Safety
    ///
    /// Nothing is checked, which is the whole of what this offers over
    /// [`Region::slice`]: the caller must ensure that `size` elements of `T`
    /// starting at this region's pointer are within the mapping it came from.
    /// A larger `size` produces a region whose tail is memory belonging to
    /// something else, or to nothing at all.
    #[inline]
    pub unsafe fn size_unchecked(&self, size: usize) -> Region<[T]> {
        Region {
            file: self.file,
            size,
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }

    /// Limit the size of the region.
    #[inline]
    pub fn size(&self, size: usize) -> Result<Region<[T]>> {
        if size > self.size {
            bail!(
                "Requested size {size} is larger than region size {}",
                self.size
            );
        }

        Ok(Region {
            file: self.file,
            size,
            ptr: self.ptr,
            _marker: PhantomData,
        })
    }

    /// Get the length of the region in count of `mem::size_of::<T>()` elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.size
    }

    /// Check if the region is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Get a pointer to the memory region.
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.ptr.cast::<T>().as_ptr().cast_const()
    }

    /// Get a mutable pointer to the memory region.
    #[inline]
    pub fn as_mut_ptr(&self) -> *mut T {
        self.ptr.cast::<T>().as_ptr()
    }

    /// Coerce the memory region into a reference.
    ///
    /// # Safety
    /// The storage must be live, initialized as `T`, and readable for the
    /// returned borrow. No alias or peer may mutate it during that borrow.
    ///
    /// ```compile_fail
    /// use client::memory::Region;
    /// fn borrow(region: &Region<[u8]>) {
    ///     let _ = region.as_slice();
    /// }
    /// ```
    #[inline]
    pub unsafe fn as_slice(&self) -> &[T] {
        unsafe { slice::from_raw_parts(self.as_ptr(), self.size) }
    }

    /// Coerce the memory region into a mutable reference.
    ///
    /// # Safety
    /// The storage must be live, initialized as `T`, and writable for the
    /// returned borrow. No alias or peer may access it during that borrow.
    ///
    /// ```compile_fail
    /// use client::memory::Region;
    /// fn borrow(region: &mut Region<[u8]>) {
    ///     let _ = region.as_slice_mut();
    /// }
    /// ```
    #[inline]
    pub unsafe fn as_slice_mut(&mut self) -> &mut [T] {
        unsafe { slice::from_raw_parts_mut(self.as_mut_ptr(), self.size) }
    }
}

impl<T> Region<T> {
    /// Construct a new region.
    ///
    /// # Safety
    /// The pointer must remain valid and aligned for `T` throughout every
    /// derived region access. The region does not own or extend its storage.
    #[inline]
    pub unsafe fn new(file: usize, size: usize, ptr: NonNull<T>) -> Self {
        Self {
            file,
            size,
            ptr: ptr.cast(),
            _marker: PhantomData,
        }
    }

    /// Read the whole region.
    ///
    /// # Safety
    ///
    /// It is up to the caller to ensure that the region is accessed in a
    /// non-contested context where it is exclusively held by the reader.
    ///
    /// Since a region might be memory-contested among multiple threads, this
    /// read is never guaranteed to result in data which is up-to-date or even
    /// partially so. We do our best regardless and make use of volatile reads
    /// to try and avoid the reading being optimized away.
    #[inline]
    pub unsafe fn read(&self) -> T
    where
        T: Copy,
    {
        unsafe { self.ptr.cast::<T>().as_ptr().read_volatile() }
    }

    /// Write the whole region.
    ///
    /// # Safety
    ///
    /// It is up to the caller to ensure that the region is accessed in a
    /// non-contested context where it is exclusively held by the reader.
    ///
    /// Since a region might be memory-contested among multiple threads, this
    /// write is never guaranteed to produce data which is visibly up-to-date or
    /// even partially so. We do our best regardless and make use of volatile
    /// reads to try and avoid the reading being optimized away.
    #[inline]
    pub unsafe fn write(&self, value: T)
    where
        T: Copy,
    {
        unsafe {
            self.ptr.cast::<T>().as_ptr().write_volatile(value);
        }
    }

    /// Erase the type signature of the region.
    #[inline]
    pub fn erase(self) -> Region<()> {
        Region {
            file: self.file,
            size: self.size,
            ptr: self.ptr.cast(),
            _marker: PhantomData,
        }
    }

    /// Get a pointer to the memory region.
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.ptr.cast::<T>().as_ptr().cast_const()
    }

    /// Get a mutable pointer to the memory region.
    #[inline]
    pub fn as_mut_ptr(&self) -> *mut T {
        self.ptr.cast::<T>().as_ptr()
    }

    /// Coerce the memory region into a reference.
    ///
    /// # Safety
    ///
    /// This is basically never sound, so don't use it for other things than
    /// debugging. The correct way to read the struct is field-wise using the
    /// [`volatile!`] macro.
    #[inline]
    pub unsafe fn as_ref(&self) -> &T {
        unsafe { self.ptr.cast().as_ref() }
    }

    /// Coerce the memory region into a mutable reference.
    ///
    /// # Safety
    ///
    /// This is basically never sound, so don't use it for other things than
    /// debugging. The correct way to read the struct is field-wise using the
    /// [`volatile!`] macro.
    #[inline]
    pub unsafe fn as_mut(&mut self) -> &mut T {
        unsafe { self.ptr.cast().as_mut() }
    }
}

impl<T> Clone for Region<T>
where
    T: ?Sized,
{
    #[inline]
    fn clone(&self) -> Self {
        Self {
            file: self.file,
            size: self.size,
            ptr: self.ptr,
            _marker: self._marker,
        }
    }
}

impl<T> fmt::Debug for Region<T>
where
    T: ?Sized,
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Region")
            .field("file", &self.file)
            .field("size", &self.size)
            .field("ptr", &self.ptr)
            .finish()
    }
}

#[derive(Debug)]
pub(crate) struct Memory {
    map: HashMap<u32, usize>,
    files: Slab<File>,
}

impl Memory {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::new(),
            files: Slab::new(),
        }
    }

    /// Insert memory.
    #[tracing::instrument(skip(self), ret(level = Level::TRACE))]
    pub(crate) fn insert(
        &mut self,
        mem_id: u32,
        ty: id::DataType,
        fd: OwnedFd,
        flags: flags::MemBlock,
    ) -> Result<usize> {
        if ty != id::DataType::MEM_FD {
            bail!("Memory {mem_id} is not a memfd type, found {ty:?}");
        }

        // If the memory is a file descriptor, get the size of the file
        // since we want to mmap it once.
        let stat = unsafe {
            let mut stat = MaybeUninit::<libc::stat>::uninit();

            if libc::fstat(fd.as_raw_fd(), stat.as_mut_ptr().cast()) == -1 {
                bail!(io::Error::last_os_error());
            }

            stat.assume_init()
        };

        let file = self.files.vacant_key();
        let size = stat.st_size as usize;

        let region = unsafe {
            let mut prot = 0;

            if flags.contains(flags::MemBlock::READABLE) {
                prot |= libc::PROT_READ;
            }

            if flags.contains(flags::MemBlock::WRITABLE) {
                prot |= libc::PROT_WRITE;
            }

            let ptr = libc::mmap(
                std::ptr::null_mut(),
                size,
                prot,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            );

            if ptr.addr().cast_signed() == -1isize {
                bail!(io::Error::last_os_error());
            }

            Region {
                file,
                ptr: NonNull::new_unchecked(ptr.cast()),
                size,
                _marker: PhantomData,
            }
        };

        self.files.insert(File {
            file,
            ty,
            _fd: fd,
            users: 1,
            region: Some(region),
        });

        if let Some(old) = self.map.insert(mem_id, file) {
            self.free_file(old);
        }

        Ok(file)
    }

    /// Remove a memory region by its identifier.
    #[tracing::instrument(skip(self))]
    pub(crate) fn remove(&mut self, mem_id: u32) {
        let Some(index) = self.map.remove(&mem_id) else {
            tracing::warn!("Tried to remove memory with id {mem_id} but it was not found");
            return;
        };

        self.free_file(index);
    }

    /// Drop a mapped memory region from an iterator.
    #[tracing::instrument(skip(self, iter))]
    pub(crate) fn free_iter<T>(&mut self, iter: impl IntoIterator<Item = Region<T>>)
    where
        T: ?Sized,
    {
        for region in iter {
            self.free_file(region.file);
        }
    }

    /// Drop a mapped memory region.
    #[tracing::instrument(skip(self))]
    pub(crate) fn free<T>(&mut self, region: Region<T>)
    where
        T: ?Sized,
    {
        self.free_file(region.file);
    }

    /// Add a user to a memory region.
    pub(crate) fn track<T>(&mut self, region: &Region<T>)
    where
        T: ?Sized,
    {
        if let Some(file) = self.files.get_mut(region.file) {
            file.users += 1;
        }
    }

    /// Map a memory to a region with accessible memory.
    pub(crate) fn map(
        &mut self,
        mem_id: u32,
        offset: usize,
        size: usize,
    ) -> Result<Region<[MaybeUninit<u8>]>> {
        let Some(file) = self
            .map
            .get_mut(&mem_id)
            .and_then(|&mut index| self.files.get_mut(index))
        else {
            bail!("Memory {mem_id} missing");
        };

        let Some(region) = &file.region else {
            bail!("Memory {mem_id} is not mapped");
        };

        if file.ty != id::DataType::MEM_FD {
            bail!("Memory {mem_id} is not a memfd type, found {:?}", file.ty);
        }

        let region = region.offset(offset, 1)?.size(size)?;
        file.users += 1;
        Ok(region)
    }

    /// Let one user of a file go, unmapping it once the last one has. An
    /// unbalanced free leaks the file rather than unmapping it under a reader.
    #[tracing::instrument(skip(self), ret(level = Level::TRACE))]
    fn free_file(&mut self, file: usize) -> bool {
        let Some(fd) = self.files.get_mut(file) else {
            return false;
        };

        let Some(users) = fd.users.checked_sub(1) else {
            tracing::error!(file, "Memory region freed more times than it was taken");
            return false;
        };

        fd.users = users;

        if users > 0 {
            return false;
        }

        self.files.remove(file);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use protocol::{flags, id};

    use super::{Memory, UNMAPPED};

    /// [`UNMAPPED`] counts the whole process, so a test reading it either side
    /// of an operation has to be the only one doing so.
    static COUNTING: Mutex<()> = Mutex::new(());

    /// How many mappings have been released so far.
    fn unmapped() -> usize {
        UNMAPPED.load(Ordering::Relaxed)
    }

    /// A memfd of `size` bytes, as the server would hand one over.
    fn memfd(size: usize) -> OwnedFd {
        unsafe {
            let fd = libc::memfd_create(c"livemix-test".as_ptr(), 0);
            assert!(fd >= 0, "memfd_create: {}", io::Error::last_os_error());
            assert_eq!(libc::ftruncate(fd, size as libc::off_t), 0);
            OwnedFd::from_raw_fd(fd)
        }
    }

    /// **A region that is let go is unmapped, not merely forgotten.** Nothing
    /// unmapped until this landed, so every `AddMem` leaked its whole mapping.
    #[test]
    fn freeing_a_region_unmaps_it() {
        let _counting = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        let mut memory = Memory::new();

        memory
            .insert(
                1,
                id::DataType::MEM_FD,
                memfd(4096),
                flags::MemBlock::READWRITE,
            )
            .unwrap();

        let region = memory.map(1, 0, 4096).unwrap();

        let before = unmapped();

        memory.remove(1);
        memory.free(region);

        assert_eq!(
            unmapped(),
            before + 1,
            "the last user went and nothing was unmapped"
        );
    }

    /// **A mapping outlives every view of it**, which is what keeps the audio
    /// thread from reading a region that has gone out from under it.
    #[test]
    fn a_mapping_waits_for_its_last_user() {
        let _counting = COUNTING.lock().unwrap_or_else(|e| e.into_inner());
        let mut memory = Memory::new();

        memory
            .insert(
                1,
                id::DataType::MEM_FD,
                memfd(4096),
                flags::MemBlock::READWRITE,
            )
            .unwrap();

        let a = memory.map(1, 0, 1024).unwrap();
        let b = memory.map(1, 1024, 1024).unwrap();

        let before = unmapped();

        memory.remove(1);
        memory.free(a);

        assert_eq!(unmapped(), before, "unmapped while a view was still held");

        memory.free(b);

        assert_eq!(unmapped(), before + 1, "the last view went and it stayed");
    }
}

#[cfg(test)]
mod region_tests {
    use super::Region;
    use core::mem::MaybeUninit;

    #[test]
    fn region_ranges_reject_overflow_and_preserve_end_boundary() {
        let mut storage = [MaybeUninit::new(0u8); 8];
        let region = unsafe { Region::from_slice(0, &mut storage) };
        assert!(region.slice(usize::MAX, 2).is_none());
        assert!(region.slice(1, usize::MAX).is_none());
        assert!(region.slice(9, 0).is_none());
        assert_eq!(region.slice(8, 0).unwrap().len(), 0);
        assert!(region.offset(usize::MAX, 8).is_err());
        assert!(region.offset(0, 0).is_err());
        assert_eq!(region.offset(1, 8).unwrap().len(), 0);
    }

    #[test]
    fn region_casts_check_alignment_and_byte_length() {
        let mut storage = [0u32; 2];
        let region = unsafe { Region::from_slice(0, &mut storage) };
        let bytes = region.cast_array::<u8>().unwrap();
        assert_eq!(bytes.len(), 8);
        assert!(bytes.slice(1, 4).unwrap().cast::<u32>().is_err());
        assert!(bytes.slice(0, 3).unwrap().cast_array::<u32>().is_err());
        assert_eq!(bytes.cast_array::<f32>().unwrap().len(), 2);
    }
}
