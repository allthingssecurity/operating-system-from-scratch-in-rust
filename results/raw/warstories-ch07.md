# War stories, chapter 7

## Four frames that were not lost (self-test, 2026-12-08)

The first version of the self-test `loader_refuses_a_bad_file` counted free frames, made a broken copy of `init`
with `Vec::from(bytes)`, asked the loader to load it, and checked that the count came back. It failed:

```
test loader_refuses_a_bad_file ... panic at kernel/src/selftest.rs:282:5
  assertion `left == right` failed
  left: 32080
 right: 32084
```

Four frames short, and the loader had refused the file before it made a page table, so it had taken nothing. The
four frames were the test's own: the copy of `init` (then 15,912 bytes) went on the kernel heap, which grew by four pages, and the heap
keeps the pages it grows into (chapter 4). Counting after the copy fixed the test. The same effect is why the
chapter's frame check compares "frames fewer" with "heap pages grown" instead of expecting the same count.
