
<re-write session scratchpad>/dump2/0800015c.bin:     file format binary


Disassembly of section .data:

0000000000000000 <.data>:
   0:	4d 85 ff             	test   r15,r15
   3:	0f 8e a7 c9 ff ff    	jle    0xffffffffffffc9b0
   9:	41 8b 8c 24 44 00 00 	mov    ecx,DWORD PTR [r12+0x44]
  10:	00 
  11:	40 8b 34 8b          	rex mov esi,DWORD PTR [rbx+rcx*4]
  15:	40 89 f7             	rex mov edi,esi
  18:	41 03 bc 24 40 00 00 	add    edi,DWORD PTR [r12+0x40]
  1f:	00 
  20:	40 89 fe             	rex mov esi,edi
  23:	40 81 e6 fc ff ff ff 	rex and esi,0xfffffffc
  2a:	40 89 b3 34 00 00 00 	rex mov DWORD PTR [rbx+0x34],esi
  31:	4d 2b bc 24 18 00 00 	sub    r15,QWORD PTR [r12+0x18]
  38:	00 
  39:	49 8b 84 24 08 00 00 	mov    rax,QWORD PTR [r12+0x8]
  40:	00 
  41:	48 85 c0             	test   rax,rax
  44:	0f 84 05 00 00 00    	je     0x4f
  4a:	49 89 c4             	mov    r12,rax
  4d:	ff 20                	jmp    QWORD PTR [rax]
  4f:	49 8d bc 24 08 00 00 	lea    rdi,[r12+0x8]
  56:	00 
  57:	41 8b 94 24 24 00 00 	mov    edx,DWORD PTR [r12+0x24]
  5e:	00 
  5f:	e9 2c c9 ff ff       	jmp    0xffffffffffffc990
	...
