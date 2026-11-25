0000000000000280 <wasm[0]::function[3]>:
     280:	push   %rbp
     281:	mov    %rsp,%rbp
     284:	mov    %rdx,%rsi
     287:	mov    0x38(%rdi),%rax
     28b:	movl   $0x3e7,0x1014(%rax)
     295:	mov    0x38(%rdi),%rax
     299:	movl   $0x1,0x1004(%rax)
     2a3:	mov    0x38(%rdi),%r9
     2a7:	mov    0x1000(%r9),%edx
     2ae:	mov    %rsi,%r8
     2b1:	mov    %r8,%rax
     2b4:	or     $0x1,%eax
     2b7:	and    $0x3ff,%eax
     2bc:	mov    %eax,0x1000(%r9)
     2c3:	mov    0x1010(%r9),%edi
     2ca:	test   $0x1,%edx
     2d0:	jne    2f2 <wasm[0]::function[3]+0x72>
     2d6:	mov    0x100c(%r9),%eax
     2dd:	lea    0x1(%rdi),%rdx
     2e1:	imul   %rax,%rdx
     2e5:	mov    %rcx,%rax
     2e8:	sub    %rdx,%rax
     2eb:	mov    %rax,0x1018(%r9)
     2f2:	movzbq 0x1004(%r9),%rax
     2fa:	test   $0x1,%eax
     2ff:	je     384 <wasm[0]::function[3]+0x104>
     305:	mov    0x1014(%r9),%eax
     30c:	lea    0x1(%rax),%rsi
     310:	lea    0x1(%rdi),%rax
     314:	imul   %rax,%rsi
     318:	test   %rsi,%rsi
     31b:	je     3a5 <wasm[0]::function[3]+0x125>
     321:	mov    0x1018(%r9),%rdx
     328:	mov    %rcx,%rax
     32b:	sub    %rdx,%rax
     32e:	xor    %rdx,%rdx
     331:	div    %rsi
     334:	mov    0x200c(%r9),%edi
     33b:	test   %edi,%edi
     33d:	je     35a <wasm[0]::function[3]+0xda>
     343:	mov    0x2000(%r9),%r10
     34a:	lea    (%rsi,%rcx,1),%r11
     34e:	sub    %rdx,%r11
     351:	cmp    %r10,%r11
     354:	jae    379 <wasm[0]::function[3]+0xf9>
     35a:	add    %rcx,%rsi
     35d:	sub    %rdx,%rsi
     360:	mov    %rsi,0x2000(%r9)
     367:	movl   $0x0,0x2008(%r9)
     372:	mov    0x200c(%r9),%edi
     379:	lea    0x1(%rdi),%r10d
     37d:	mov    %r10d,0x200c(%r9)
     384:	sub    $0x1,%r8d
     388:	lea    0x7(%rcx),%rax
     38c:	test   %r8d,%r8d
     38f:	je     3a0 <wasm[0]::function[3]+0x120>
     395:	mov    %rax,%rcx
     398:	mov    %r8,%rsi
     39b:	jmp    2a7 <wasm[0]::function[3]+0x27>
     3a0:	mov    %rbp,%rsp
     3a3:	pop    %rbp
     3a4:	ret
     3a5:	ud2
	...

00000000000003c0 <wasm[0]::function[4]>:
