
<re-write session scratchpad>/dump/080001ac.bin:     file format binary


Disassembly of section .data:

0000000000000000 <.data>:
   0:	4d 85 ff             	test   r15,r15
   3:	0f 8e 67 dc ff ff    	jle    0xffffffffffffdc70
   9:	41 8b 8c 24 40 00 00 	mov    ecx,DWORD PTR [r12+0x40]
  10:	00 
  11:	40 8b 34 8b          	rex mov esi,DWORD PTR [rbx+rcx*4]
  15:	40 89 f7             	rex mov edi,esi
  18:	41 03 bc 24 44 00 00 	add    edi,DWORD PTR [r12+0x44]
  1f:	00 
  20:	40 89 f8             	rex mov eax,edi
  23:	8d 88 00 00 00 e0    	lea    ecx,[rax-0x20000000]
  29:	81 f9 ff ff 0b 00    	cmp    ecx,0xbffff
  2f:	0f 87 4b 00 00 00    	ja     0x80
  35:	49 8b 96 38 00 00 00 	mov    rdx,QWORD PTR [r14+0x38]
  3c:	40 0f b6 34 0a       	rex movzx esi,BYTE PTR [rdx+rcx*1]
  41:	41 8b 8c 24 48 00 00 	mov    ecx,DWORD PTR [r12+0x48]
  48:	00 
  49:	40 89 34 8b          	rex mov DWORD PTR [rbx+rcx*4],esi
  4d:	4d 2b bc 24 18 00 00 	sub    r15,QWORD PTR [r12+0x18]
  54:	00 
  55:	49 8b 84 24 08 00 00 	mov    rax,QWORD PTR [r12+0x8]
  5c:	00 
  5d:	48 85 c0             	test   rax,rax
  60:	0f 84 05 00 00 00    	je     0x6b
  66:	49 89 c4             	mov    r12,rax
  69:	ff 20                	jmp    QWORD PTR [rax]
  6b:	49 8d bc 24 08 00 00 	lea    rdi,[r12+0x8]
  72:	00 
  73:	41 8b 94 24 24 00 00 	mov    edx,DWORD PTR [r12+0x24]
  7a:	00 
  7b:	e9 d0 db ff ff       	jmp    0xffffffffffffdc50
  80:	8d 88 00 00 00 f8    	lea    ecx,[rax-0x8000000]
  86:	81 f9 ff ff 1f 00    	cmp    ecx,0x1fffff
  8c:	0f 87 0c 00 00 00    	ja     0x9e
  92:	49 8b 96 30 00 00 00 	mov    rdx,QWORD PTR [r14+0x30]
  99:	e9 9e ff ff ff       	jmp    0x3c
  9e:	89 c6                	mov    esi,eax
  a0:	ba 01 00 00 00       	mov    edx,0x1
  a5:	4c 89 f7             	mov    rdi,r14
  a8:	48 b8 50 3d 89 ee 95 	movabs rax,0x5595ee893d50
  af:	55 00 00 
  b2:	ff d0                	call   rax
  b4:	48 85 c0             	test   rax,rax
  b7:	0f 88 08 00 00 00    	js     0xc5
  bd:	40 89 c6             	rex mov esi,eax
  c0:	e9 7c ff ff ff       	jmp    0x41
  c5:	e9 c6 db ff ff       	jmp    0xffffffffffffdc90
  ca:	00 00                	add    BYTE PTR [rax],al
  cc:	00 00                	add    BYTE PTR [rax],al
	...
