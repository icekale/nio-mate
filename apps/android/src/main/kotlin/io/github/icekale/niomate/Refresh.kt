package io.github.icekale.niomate

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import org.json.JSONException
import java.io.IOException
import kotlin.concurrent.thread

private const val PERIODIC = 1
private const val ONCE = 2
/** 系统允许的最短间隔 */
private const val INTERVAL = 15 * 60_000L

/** 定时读服务器：发出新提醒，更新桌面小组件。 */
class Refresh : JobService() {
    override fun onStartJob(job: JobParameters): Boolean {
        thread {
            refresh(this)
            jobFinished(job, false)
        }
        return true
    }

    override fun onStopJob(job: JobParameters) = false

    companion object {
        fun schedule(context: Context) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            if (jobs.getPendingJob(PERIODIC) == null) jobs.schedule(job(context, PERIODIC).setPeriodic(INTERVAL).setPersisted(true).build())
        }

        /** 离开应用、添加小组件时马上更新一次。 */
        fun now(context: Context) {
            context.getSystemService(JobScheduler::class.java).schedule(job(context, ONCE).build())
        }

        private fun job(context: Context, id: Int) = JobInfo.Builder(id, ComponentName(context, Refresh::class.java))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)

        /** 两个任务可能同时运行，一个一个来，免得同一条提醒发两次。 */
        @Synchronized
        private fun refresh(context: Context) {
            val server = Server.load(context) ?: return
            try {
                showNotices(context, server)
            } catch (_: IOException) {
            } catch (_: JSONException) {
            } catch (_: Refused) {
            }
            CarWidget.refresh(context, server)
        }
    }
}
