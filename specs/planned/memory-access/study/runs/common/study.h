/* The window's triggers of the study's programs (../README.md), as functions of their own. The plugin opens the
 * window at the instruction after BKPT #1 only if QEMU translates that instruction after the BKPT (the spike's §2); in
 * a loop the code after an inlined trigger has run, and was translated, before. Here it is the function's return,
 * which runs only after the BKPT. */
#ifndef STUDY_H
#define STUDY_H

void study_start(void);
void study_stop(void);

#endif
