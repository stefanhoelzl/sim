
<re-write session scratchpad>/dump/0800015c.bin:     file format binary


Disassembly of section .data:

0000000000000000 <.data>:
   0:	4d 85 ff             	test   r15,r15
   3:	0f 8e c7 c8 ff ff    	jle    0xffffffffffffc8d0
   9:	41 8b 8c 24 44 00 00 	mov    ecx,DWORD PTR [r12+0x44]
  10:	00 
  11:	40 8b 34 8b          	rex mov esi,DWORD PTR [rbx+rcx*4]
  15:	40 89 f7             	rex mov edi,esi
  18:	41 03 bc 24 40 00 00 	add    edi,DWORD PTR [r12+0x40]
  1f:	00 
  20:	40 3b fe             	rex cmp edi,esi
  23:	0f 92 c1             	setb   cl
  26:	44 0f b6 c1          	movzx  r8d,cl
  2a:	41 89 f0             	mov    r8d,esi
  2d:	41 31 f8             	xor    r8d,edi
  30:	41 8b b4 24 40 00 00 	mov    esi,DWORD PTR [r12+0x40]
  37:	00 
  38:	40 31 fe             	rex xor esi,edi
  3b:	45 89 c1             	mov    r9d,r8d
  3e:	41 21 f1             	and    r9d,esi
  41:	44 89 ce             	mov    esi,r9d
  44:	40 c1 ee 1f          	rex shr esi,0x1f
  48:	40 89 fe             	rex mov esi,edi
  4b:	40 81 e6 fc ff ff ff 	rex and esi,0xfffffffc
  52:	40 89 b3 34 00 00 00 	rex mov DWORD PTR [rbx+0x34],esi
  59:	4d 2b bc 24 18 00 00 	sub    r15,QWORD PTR [r12+0x18]
  60:	00 
  61:	49 8b 84 24 08 00 00 	mov    rax,QWORD PTR [r12+0x8]
  68:	00 
  69:	48 85 c0             	test   rax,rax
  6c:	0f 84 05 00 00 00    	je     0x77
  72:	49 89 c4             	mov    r12,rax
  75:	ff 20                	jmp    QWORD PTR [rax]
  77:	49 8d bc 24 08 00 00 	lea    rdi,[r12+0x8]
  7e:	00 
  7f:	41 8b 94 24 24 00 00 	mov    edx,DWORD PTR [r12+0x24]
  86:	00 
  87:	e9 24 c8 ff ff       	jmp    0xffffffffffffc8b0
  8c:	00 00                	add    BYTE PTR [rax],al
	...
