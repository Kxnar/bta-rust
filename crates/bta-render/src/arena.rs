use crate::gpu::buffer;
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, ops::Range};
use wgpu::{Buffer, BufferUsages, Device, Queue};

#[derive(Default)]
struct Slab {
    free: BTreeMap<u32, u32>,
}
impl Slab {
    fn take(&mut self, len: u32) -> Option<Range<u32>> {
        if len == 0 {
            return Some(0..0);
        }
        let (&start, &end) = self.free.iter().find(|(s, e)| **e - **s >= len)?;
        self.free.remove(&start);
        if start + len < end {
            self.free.insert(start + len, end);
        }
        Some(start..start + len)
    }
    fn release(&mut self, mut r: Range<u32>) {
        if r.is_empty() {
            return;
        }
        if let Some((&s, &e)) = self.free.range(..r.start).next_back()
            && e == r.start
        {
            self.free.remove(&s);
            r.start = s;
        }
        if let Some(e) = self.free.remove(&r.end) {
            r.end = e;
        }
        self.free.insert(r.start, r.end);
    }
}
/// Offsets are measured in elements. Growth preserves all live offsets.
pub(crate) struct QuadArena {
    pub(crate) buffer: Buffer,
    slab: Slab,
    capacity: u32,
    stride: u32,
    usage: BufferUsages,
    pub(crate) generation: u64,
}
impl QuadArena {
    pub(crate) fn new(d: &Device, bytes: u32, stride: u32, usage: BufferUsages) -> Self {
        let usage = usage | BufferUsages::COPY_SRC | BufferUsages::COPY_DST;
        let capacity = bytes / stride;
        let mut slab = Slab::default();
        slab.release(0..capacity);
        Self {
            buffer: buffer(
                d,
                "section geometry arena",
                u64::from(capacity) * u64::from(stride),
                usage,
            ),
            capacity,
            slab,
            stride,
            usage,
            generation: 0,
        }
    }
    pub(crate) fn upload<T: bytemuck::Pod>(
        &mut self,
        d: &Device,
        q: &Queue,
        data: &[T],
    ) -> Result<Range<u32>> {
        assert_eq!(size_of::<T>(), self.stride as usize);
        let len = u32::try_from(data.len())?;
        let range = if let Some(r) = self.slab.take(len) {
            r
        } else {
            let limit = if self.usage.contains(BufferUsages::STORAGE) {
                d.limits().max_storage_buffer_binding_size
            } else {
                d.limits().max_buffer_size
            };
            let max = (limit / u64::from(self.stride)).min(u64::from(u32::MAX)) as u32;
            let tail = self
                .slab
                .free
                .last_key_value()
                .filter(|(_, e)| **e == self.capacity)
                .map_or(0, |(s, e)| e - s);
            let required = u64::from(self.capacity - tail) + u64::from(len);
            ensure!(
                required <= u64::from(max),
                "geometry exceeds adapter arena limit"
            );
            let next = self
                .capacity
                .saturating_mul(2)
                .max(required as u32)
                .min(max);
            let buf = buffer(
                d,
                "grown geometry arena",
                u64::from(next) * u64::from(self.stride),
                self.usage,
            );
            let mut enc = d.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(&self.buffer, 0, &buf, 0, Some(self.buffer.size()));
            q.submit([enc.finish()]);
            self.buffer = buf;
            self.generation += 1;
            self.slab.release(self.capacity..next);
            self.capacity = next;
            self.slab.take(len).unwrap()
        };
        if len != 0 {
            q.write_buffer(
                &self.buffer,
                u64::from(range.start) * u64::from(self.stride),
                bytemuck::cast_slice(data),
            );
        }
        Ok(range)
    }
    pub(crate) fn release(&mut self, r: Range<u32>) {
        self.slab.release(r)
    }
    pub(crate) fn reset(&mut self) {
        self.slab.free.clear();
        self.slab.release(0..self.capacity);
    }
}
/// Reusable frame data; only capacity changes require re-binding.
pub(crate) struct Stream {
    pub(crate) buf: Buffer,
    usage: BufferUsages,
    label: &'static str,
}
impl Stream {
    pub(crate) fn new(d: &Device, label: &'static str, usage: BufferUsages) -> Self {
        let usage = usage | BufferUsages::COPY_DST;
        Self {
            buf: buffer(d, label, 256, usage),
            usage,
            label,
        }
    }
    pub(crate) fn reserve(&mut self, d: &Device, size: u64) -> bool {
        if self.buf.size() >= size {
            return false;
        }
        self.buf = buffer(d, self.label, size.next_power_of_two(), self.usage);
        true
    }
    pub(crate) fn write<T: bytemuck::Pod>(&mut self, d: &Device, q: &Queue, data: &[T]) -> bool {
        let bytes = bytemuck::cast_slice(data);
        let changed = self.reserve(d, bytes.len() as u64);
        if !bytes.is_empty() {
            q.write_buffer(&self.buf, 0, bytes);
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recycle_and_coalesce() {
        let mut s = Slab::default();
        s.release(0..32);
        let a = s.take(8).unwrap();
        let b = s.take(12).unwrap();
        assert_eq!(s.take(16), None);
        s.release(a);
        assert_eq!(s.take(8), Some(0..8));
        s.release(0..8);
        s.release(b);
        assert_eq!(s.take(32), Some(0..32));
        s.free.clear();
        s.release(0..32);
        assert_eq!(s.take(32), Some(0..32));
    }
}
